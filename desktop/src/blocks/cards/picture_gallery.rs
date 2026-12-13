use super::*;
use crate::{
    conversation::images::{ConversationImage, GalleryItem, ThumbnailBounds, open_gallery},
    protocol::{GenImage, ShownMediaKind},
};
use gpui::{Entity, MouseButton};
use crate::theme::tooltip::{Tip, media_icon};
use gpui_component::{Disableable, Selectable};
use gpui_kit_assets::IconName;

gpui_kit_assets::icon_assets!(GalleryAssets, [AudioWaveform]);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    One,
    Side,
    Grid,
}

impl Mode {
    const OPTIONS: [Self; 3] = [Self::One, Self::Side, Self::Grid];

    fn label(self) -> &'static str {
        tr(match self {
            Self::One => "One",
            Self::Side => "Side by side",
            Self::Grid => "Grid",
        })
    }

    fn icon(self) -> IconName {
        match self {
            Self::One => IconName::Square,
            Self::Side => IconName::Columns2,
            Self::Grid => IconName::LayoutGrid,
        }
    }
}

#[derive(IntoElement)]
pub(super) struct PictureGallery {
    label: SharedString,
    images: Vec<GenImage>,
    target: Target,
    palette: Palette,
    scale: TextScale,
}

impl PictureGallery {
    pub(super) fn new(
        label: String,
        images: &[GenImage],
        target: Target,
        ctx: &BlockContext<'_>,
    ) -> Self {
        Self {
            label: label.into(),
            images: images.to_vec(),
            target,
            palette: ctx.palette,
            scale: ctx.text_scale,
        }
    }
}

impl RenderOnce for PictureGallery {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.palette;
        let total = self.images.len();
        let desktop = self.target.desktop.upgrade();
        let mode = desktop.as_ref()
            .and_then(|app| app.read(cx).picture_gallery_mode(&self.target.id))
            .map_or_else(
                || if total >= 4 { Mode::Grid } else { Mode::One },
                |mode| Mode::OPTIONS[mode],
            );
        let origin = desktop.and_then(|app| app.read(cx).web_url());
        let state = window.use_keyed_state(
            (ElementId::from("picture-page"), SharedString::from(self.target.id.clone())),
            cx,
            |_, _| 0usize,
        );
        let index = (*state.read(cx)).min(total - 1);
        let names: Vec<SharedString> = self.images.iter().map(|image| {
            Path::new(&image.path)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(&image.path)
                .to_owned()
                .into()
        }).collect();
        let is_video = |index: usize| self.images[index].kind == Some(ShownMediaKind::Video);
        let is_pdf = |index: usize| self.images[index].kind == Some(ShownMediaKind::Pdf);
        let is_audio = |index: usize| self.images[index].kind == Some(ShownMediaKind::Audio);
        let is_picture = |index: usize| self.images[index].kind.is_none();
        let pages: Rc<[_]> = self.images.iter().zip(&names).enumerate().map(|(index, (image, name))| {
            let actions = || -> Option<Rc<dyn Fn() -> AnyElement>> {
                let path = captions_path(image)?;
                Some(Rc::new(move || captions_menu(path.clone(), p)))
            };
            let item = match image.kind {
                Some(ShownMediaKind::Video) => {
                    let actions = actions();
                    let (image, name, target) = (image.clone(), name.clone(), self.target.clone());
                    GalleryItem::Media {
                        body: Rc::new(move || video::VideoCard::picture(
                            &image, index, name.clone(), target.clone(), p, true,
                        ).into_any_element()),
                        actions,
                        drag_to_page: !cfg!(target_os = "linux"),
                    }
                }
                Some(ShownMediaKind::Audio) => {
                    let actions = actions();
                    let (image, target) = (image.clone(), self.target.clone());
                    GalleryItem::Media {
                        body: Rc::new(move || crate::media::audio::card(
                            &image, ("gallery-audio", index), target.desktop.clone(), p,
                        ).into_any_element()),
                        actions,
                        drag_to_page: true,
                    }
                }
                Some(ShownMediaKind::Pdf) => {
                    let (image, target) = (image.clone(), self.target.clone());
                    let file = image.clone();
                    GalleryItem::Media {
                        body: Rc::new(move || pdf::PdfCard::new(&image, index, target.clone(), p, true).into_any_element()),
                        actions: Some(Rc::new(move || div().children(pdf::outside_button(&file)).into_any_element())),
                        drag_to_page: false,
                    }
                }
                _ => GalleryItem::Picture(ConversationImage::picture(image, origin.as_deref(), false)),
            };
            (item, name.clone())
        }).collect();
        let open = |index: usize, thumbnail: Option<ThumbnailBounds>| {
            let pages = pages.clone();
            let desktop = self.target.desktop.clone();
            let title = self.label.clone();
            move |window: &mut Window, cx: &mut App| {
                open_gallery(pages.clone(), index, title.clone(), desktop.clone(), window, cx, thumbnail.clone());
            }
        };
        let height = px(420.).min(window.viewport_size().height * 0.6);
        let preview = |index: usize, fit: ObjectFit, strip: bool| {
            if is_pdf(index) {
                let pdf_height = if mode == Mode::One { f32::from(height - px(40.)) } else { 144. };
                return pdf::tile(&self.images[index], index, &self.target, p, strip, pdf_height).into_any_element();
            }
            if is_audio(index) {
                use gpui::AssetSource as _;
                return div().absolute().inset_0().rounded(px(6.)).bg(p.surface)
                    .flex().items_center().justify_center()
                    .children(GalleryAssets.load(IconName::AudioWaveform.path().as_ref()).ok().flatten()
                        .map(|data| gpui::svg().data(&data).size(px(22.)).text_color(p.muted)))
                    .into_any_element();
            }
            if is_video(index) {
                let tile = div().absolute().inset_0().rounded(px(6.)).bg(p.surface)
                    .flex().items_center().justify_center();
                #[cfg(target_os = "linux")]
                let tile = tile.when(is_video(index), |tile| {
                    tile.child(video::Poster(self.images[index].src.clone(), self.target.desktop.clone()))
                });
                return tile
                    .child(div().flex().items_center().justify_center().size(px(if strip { 20. } else { 34. })).rounded_full()
                        .bg(p.soft).text_color(p.ink)
                        .child(crate::dock::chrome_icon(IconName::Play).size(px(if strip { 10. } else { 16. }))))
                    .into_any_element();
            }
            img(ConversationImage::picture(&self.images[index], origin.as_deref(), true).thumbnail())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(fit)
                .rounded(px(6.))
                .with_fallback(|| div().p(px(8.)).child(tr("The image could not be loaded.")).into_any_element())
                .into_any_element()
        };
        let tile_bounds: Vec<_> = (0..total).map(|_| ThumbnailBounds::default()).collect();
        let tile = |index: usize, fit, window: &mut Window, cx: &mut App| {
            let focus = window.use_keyed_state(
                SharedString::from(format!("picture-tile-focus-{}-{index}", self.target.id)),
                cx,
                |_, cx| cx.focus_handle(),
            ).read(cx).clone();
            let bounds = tile_bounds[index].clone();
            let on_click = open(index, Some(bounds.clone()));
            let on_key = on_click.clone();
            div()
                .id(("picture-tile", index))
                .relative()
                .w_full()
                .overflow_hidden()
                .rounded(px(6.))
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(names[index].clone())
                .track_focus(&focus)
                .tab_stop(true)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
                .on_key_down(move |event, window, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        on_key(window, cx);
                    }
                })
                .on_click(move |_, window, cx| on_click(window, cx))
                .child(preview(index, fit, false))
                .child(canvas(move |tile, window, _| {
                    bounds.set(Some(tile.intersect(&window.content_mask().bounds)));
                }, |_, (), _, _| {}).absolute().size_full())
        };
        let audio_slide = |page: usize| {
            div().w_full().min_w_0().rounded(px(6.)).overflow_hidden()
                .child(crate::media::audio::card(
                    &self.images[page],
                    (SharedString::from(format!("picture-audio-{}", self.target.id)), page),
                    self.target.desktop.clone(),
                    p,
                ))
        };
        let body = if mode == Mode::One {
            let arrow = |previous: bool, state: &Entity<usize>| {
                let state = state.clone();
                let title = tr(if previous { "Previous image" } else { "Next image" });
                let button = Button::new(if previous { "picture-prev" } else { "picture-next" })
                    .size(px(32.))
                    .rounded_full()
                    .icon(if previous { IconName::ChevronLeft } else { IconName::ChevronRight })
                    .accessibility_label(title)
                    .disabled(if previous { index == 0 } else { index + 1 == total })
                    .on_click(move |_, window, cx| {
                        state.update(cx, |page, _| *page = if previous { index - 1 } else { index + 1 });
                        window.refresh();
                    });
                Tip::new(if previous { "picture-prev-tip" } else { "picture-next-tip" }, title, button)
            };
            div()
                .child(
                    div()
                        .relative()
                        .bg(p.soft)
                        .p(px(12.))
                        .when(is_audio(index), |el| el.px(px(48.)).child(audio_slide(index)))
                        .when(!is_audio(index), |el| {
                            el.child(tile(index, ObjectFit::Contain, window, cx).h(height - px(24.)))
                        })
                        .children((index > 0).then(|| {
                            div().absolute().left(px(12.)).top_0().bottom_0()
                                .flex().items_center().child(arrow(true, &state))
                        }))
                        .children((index + 1 < total).then(|| {
                            div().absolute().right(px(12.)).top_0().bottom_0()
                                .flex().items_center().child(arrow(false, &state))
                        })),
                )
                .child(
                    div().id("picture-strip").w_full().min_w_0().flex().overflow_x_scroll().items_center().gap(px(8.)).p(px(12.))
                        .children((0..total).map(|page| {
                            let state = state.clone();
                            div()
                                .id(("picture-dot", page))
                                .relative()
                                .size(px(56.))
                                .flex_none()
                                .rounded(px(6.))
                                .border_1()
                                .border_color(if index == page { p.accent } else { p.line })
                                .cursor_pointer()
                                .role(Role::Button)
                                .aria_label(names[page].clone())
                                .on_click(move |_, window, cx| {
                                    state.update(cx, |index, _| *index = page);
                                    window.refresh();
                                })
                                .child(preview(page, ObjectFit::Cover, true))
                        }))
                        .child(muted(p, names[index].clone()).ml_auto().flex_none().font_family(CODE_FONT)),
                )
        } else {
            let columns = total.min(3);
            div().flex().flex_col().gap(px(10.)).p(px(12.)).bg(p.soft)
                .children((0..total).step_by(columns).map(|row| {
                    let end = (row + columns).min(total);
                    div().flex().items_start().gap(px(10.))
                        .children((row..end).map(|page| {
                            let tile = if mode == Mode::Grid {
                                tile(page, ObjectFit::Cover, window, cx).aspect_ratio(1.).into_any_element()
                            } else {
                                tile(page, ObjectFit::Contain, window, cx).h(px(220.)).into_any_element()
                            };
                            div()
                                .flex_1().min_w_0()
                                .child(tile).child(
                                muted(p, names[page].clone()).font_family(CODE_FONT).mt(px(4.)).text_center().truncate(),
                            )
                        }))
                        .children((end - row..columns).map(|_| div().flex_1().min_w_0()))
                }))
        };
        let target = self.target.clone();
        let copy = is_picture(index).then(|| {
            ConversationImage::picture(&self.images[index], origin.as_deref(), false)
                .copy_button(self.target.desktop.clone())
        });
        let compare = if mode == Mode::Side {
            let mut pictures = self.images.iter().filter(|image| image.kind.is_none());
            pictures.next().zip(pictures.next()).map(|(a, b)| {
                let (a, b, desktop) = (a.clone(), b.clone(), self.target.desktop.clone());
                let button = Button::new("picture-compare").small().ghost().cursor_pointer()
                    .icon(media_icon(IconName::SquareSplitHorizontal))
                    .accessibility_label(tr("Compare images"))
                    .on_click(move |_, window, cx| {
                        crate::media::compare::open_compare([&a, &b], desktop.clone(), p, window, cx);
                    });
                Tip::new("picture-compare-tip", tr("Compare images"), button)
            })
        } else {
            None
        };
        let open_current = open(index, Some(tile_bounds[index].clone()));
        let full = Button::new("picture-full")
            .size(px(22.))
            .ghost()
            .icon(IconName::Maximize)
            .accessibility_label(tr("Full screen"))
            .on_click(move |_, window, cx| open_current(window, cx));
        let full = Tip::new("picture-full-tip", tr("Full screen"), full);
        // One icon button per layout; a click picks it, like the segmented group it replaces.
        let modes = Mode::OPTIONS.into_iter().enumerate().map(|(position, option)| {
            let target = target.clone();
            let button = Button::new(option.label())
                .size(px(26.))
                .ghost()
                .cursor_pointer()
                .icon(media_icon(option.icon()))
                .accessibility_label(option.label())
                .selected(option == mode)
                .when(option == mode, |button| button.bg(p.soft).text_color(p.accent_text))
                .on_click(move |_, _, cx| {
                    let _ = target.desktop.update(cx, |app, cx| app.set_picture_gallery_mode(&target.id, position, cx));
                });
            Tip::new(("picture-mode-tip", position), option.label(), button)
        });
        div()
            .id((ElementId::from("picture-gallery"), SharedString::from(self.target.id)))
            .w_full()
            .min_w_0()
            .overflow_hidden()
            .rounded(px(10.))
            .border_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_color(p.ink)
            .text_size(self.scale.reading_size(TypeRole::Meta))
            .line_height(px(18. * self.scale.multiplier()))
            .child(
                div().flex().flex_wrap().items_center().gap(px(8.))
                    .px(px(12.)).py(px(7.)).border_b_1().border_color(p.line)
                    .bg(color(p, "--surface2", p.soft))
                    .child(tag(p, "show_image", "neutral").flex_none().font_family(CODE_FONT))
                    .child(div().flex_1().min_w_0().truncate().child(self.label))
                    .children((mode == Mode::One).then(|| muted(p, format!("{} / {total}", index + 1)).flex_none()))
                    .child(
                        div()
                            .id("picture-layout")
                            .role(Role::Group)
                            .aria_label(tr("Gallery layout"))
                            .flex()
                            .flex_none()
                            .gap(px(2.))
                            .children(modes),
                    )
                    .child(div().flex().flex_none().items_center().gap(px(4.))
                        .children(compare)
                        .children(copy)
                        .child(full)),
            )
            .child(body)
    }
}
