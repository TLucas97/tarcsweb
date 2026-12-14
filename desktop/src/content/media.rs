//! A saved revision in the app's own players: the native video player, the picture thumb, the wave card.

use super::Desktop;
use crate::{
    conversation::images::ConversationImage,
    media::AnchorTarget,
    protocol::{ContentRevisionView, ContentRevisionViewKind, GenImage, ReviewAnchor, ShownMediaKind},
    theme::Palette,
};
use gpui::{
    AnyElement, App, ElementId, IntoElement, ObjectFit, ParentElement as _, RenderOnce, SharedString,
    Styled as _, StyledImage as _, WeakEntity, Window, div, img, px,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Video,
    Image,
    Audio,
}

#[derive(Clone)]
pub(crate) struct Source {
    pub path: String,
    pub url: Option<String>,
    pub kind: Kind,
}

impl Source {
    pub fn revision(rev: &ContentRevisionView) -> Self {
        Self {
            path: rev.path.clone(),
            url: Some(rev.url.clone()).filter(|url| !url.is_empty()),
            kind: match rev.kind {
                ContentRevisionViewKind::Video => Kind::Video,
                ContentRevisionViewKind::Audio => Kind::Audio,
                _ => Kind::Image,
            },
        }
    }

    pub fn local(&self) -> Option<PathBuf> {
        let path = Path::new(&self.path);
        (path.is_absolute() && path.exists()).then(|| path.to_path_buf())
    }

    fn remote(&self, desktop: &WeakEntity<Desktop>, cx: &App) -> Option<String> {
        let url = self.url.as_ref()?;
        let origin = crate::live_frame::origin(desktop, cx)?;
        Some(format!("{origin}{url}"))
    }

    pub fn image(&self, desktop: &WeakEntity<Desktop>, cx: &App) -> ConversationImage {
        match (self.local(), self.remote(desktop, cx)) {
            (None, Some(url)) => ConversationImage::Remote(url.into()),
            (local, _) => ConversationImage::Local(local.unwrap_or_else(|| PathBuf::from(&self.path))),
        }
    }

    fn uri(&self, desktop: &WeakEntity<Desktop>, cx: &App) -> String {
        match self.local() {
            #[cfg(target_os = "linux")]
            Some(path) => glib::filename_to_uri(&path, None).map(|uri| uri.to_string()).unwrap_or_default(),
            #[cfg(not(target_os = "linux"))]
            Some(path) => gpui::http_client::Url::from_file_path(path).map(String::from).unwrap_or_default(),
            None => self.remote(desktop, cx).unwrap_or_default(),
        }
    }
}

pub(crate) fn file_name(path: &str) -> String {
    Path::new(path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_owned())
}

/// The player for one revision. `key` keeps the native player alive across frames.
#[derive(IntoElement)]
pub(crate) struct Media {
    pub key: SharedString,
    pub source: Source,
    pub title: SharedString,
    pub desktop: WeakEntity<Desktop>,
    pub palette: Palette,
    pub anchor_target: AnchorTarget,
    pub marks: Vec<(usize, Vec<ReviewAnchor>)>,
}

impl RenderOnce for Media {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.source.kind {
            Kind::Image => div()
                .p(px(12.))
                .child(self.source.image(&self.desktop, cx).tool_thumbnail(
                    ElementId::from((ElementId::from("content-pic"), self.key.clone())),
                    self.title,
                    self.desktop,
                ))
                .into_any_element(),
            Kind::Audio => {
                let image = GenImage {
                    src: self.source.url.clone().unwrap_or_default(),
                    path: self.source.path.clone(),
                    kind: Some(ShownMediaKind::Audio),
                    local_path: self.source.local().map(|path| path.display().to_string()),
                };
                crate::media::audio::card(&image, (ElementId::from("content-audio"), self.key), self.desktop, self.palette)
                    .name(self.title)
                    .anchor_target(self.anchor_target)
                    .review_ranges(self.marks.into_iter().flat_map(|(_, anchors)| anchors).collect())
                    .into_any_element()
            }
            Kind::Video => video(self, window, cx),
        }
    }
}

fn video(media: Media, window: &mut Window, cx: &mut App) -> AnyElement {
    let uri = media.source.uri(&media.desktop, cx);
    let palette = media.palette;
    let player = window.use_keyed_state((ElementId::from("content-video"), media.key.clone()), cx, |window, cx| {
        crate::media::video::Player::new(uri, media.title, Some(media.desktop), palette, window, cx)
    });
    player.update(cx, |player, _| {
        player.card(palette, false, false);
        player.set_anchor_target(media.anchor_target);
        let marks = media.marks.into_iter().filter_map(|(number, anchors)| {
            let (pts_us, end_us) = anchors.iter().find_map(|anchor| match anchor {
                ReviewAnchor::Time { pts_us, .. } => Some((*pts_us as u64, None)),
                ReviewAnchor::TimeRange { start_us, end_us, .. } => Some((*start_us as u64, Some(*end_us as u64))),
                _ => None,
            })?;
            let point = anchors.iter().find_map(|anchor| match anchor {
                ReviewAnchor::Point { x, y, .. } => Some((*x as f32, *y as f32)),
                _ => None,
            });
            Some(crate::media::video::ReviewMark { number, pts_us, end_us, point })
        }).collect();
        player.set_review_marks(marks);
    });
    if player.read(cx).full {
        return div().w_full().aspect_ratio(16. / 9.).into_any_element();
    }
    player.into_any_element()
}

/// A square preview for list rows: the picture, the video's poster, or a wave mark.
#[derive(IntoElement)]
pub(crate) struct Thumb {
    pub source: Option<Source>,
    pub size: f32,
    pub desktop: WeakEntity<Desktop>,
    pub palette: Palette,
}

impl RenderOnce for Thumb {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let frame = div()
            .relative()
            .flex_none()
            .size(px(self.size))
            .rounded(px(7.))
            .overflow_hidden()
            .bg(p.soft)
            .flex()
            .items_center()
            .justify_center()
            .text_color(p.muted);
        let Some(source) = self.source else { return frame };
        match source.kind {
            Kind::Image => frame.child(
                img(source.image(&self.desktop, cx).thumbnail())
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            ),
            Kind::Audio => frame.child(wave_icon().size(px(18.))),
            Kind::Video => poster(frame, source, self.desktop, window, cx),
        }
    }
}

fn poster(frame: gpui::Div, source: Source, desktop: WeakEntity<Desktop>, window: &mut Window, cx: &mut App) -> gpui::Div {
    let uri = source.uri(&desktop, cx);
    if uri.is_empty() {
        return frame;
    }
    let thumb = window.use_keyed_state(SharedString::from(format!("content-thumb:{uri}")), cx, |_, cx| {
        crate::media::video::Thumbnail::new(uri, cx)
    });
    frame.child(thumb)
}

pub(crate) fn wave_icon() -> gpui_component::Icon {
    crate::dock::path_icon(14, "M1.8 7h1M4 4.6v4.8M6.2 2.8v8.4M8.4 5v4M10.6 3.8v6.4M12.4 7h-.2")
}

pub(crate) fn assets_icon() -> gpui_component::Icon {
    crate::dock::path_icon(14, "M3.6 2.4h6.8a1.8 1.8 0 0 1 1.8 1.8v5.6a1.8 1.8 0 0 1-1.8 1.8H3.6a1.8 1.8 0 0 1-1.8-1.8V4.2a1.8 1.8 0 0 1 1.8-1.8zM5.8 5.4v3.2L8.6 7z")
}
