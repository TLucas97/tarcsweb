fn session_file(
    image: &crate::protocol::GenImage,
    target: &super::Target,
) -> Option<(String, String)> {
    (!target.session.is_empty()).then(|| {
        (
            target.session.clone(),
            image.local_path.as_ref().unwrap_or(&image.path).clone(),
        )
    })
}

#[cfg(not(target_os = "linux"))]
fn local_uri(src: &str) -> Option<String> {
    let (_, path) = src.strip_prefix("/files/local/")?.split_once('/')?;
    let path = path.split(['?', '#']).next()?;
    #[cfg(windows)]
    let path = path.replace("%3A", ":").replace("%5C", "/").replace("%2F", "/");
    let uri = gpui::http_client::Url::parse(&format!("file:///{}", path.trim_start_matches('/')))
        .ok()?;
    uri.to_file_path().ok()?;
    Some(uri.into())
}

#[cfg(target_os = "linux")]
fn local_uri(src: &str) -> Option<String> {
    let (_, path) = src.strip_prefix("/files/local/")?.split_once('/')?;
    let path = glib::uri_unescape_string(path.split(['?', '#']).next()?, None::<&str>)?;
    glib::filename_to_uri(format!("/{}", path.trim_start_matches('/')), None)
        .ok()
        .map(|uri| uri.to_string())
}

pub(super) fn outside_button(
    image: &crate::protocol::GenImage,
    target: &super::Target,
) -> Option<crate::theme::tooltip::Tip> {
    use super::*;
    use crate::theme::tooltip::Tip;
    use gpui_kit_assets::IconName;
    let button = Button::new("video-outside")
        .small()
        .ghost()
        .cursor_pointer()
        .icon(IconName::ExternalLink)
        .accessibility_label(tr("Open outside"));
    let tipped = |button| Tip::new("video-outside-tip", tr("Open outside"), button);
    if let Some((session_id, path)) = session_file(image, target) {
        let desktop = target.desktop.clone();
        return Some(tipped(button.on_click(move |_, _, cx| {
            let _ = desktop.update(cx, |app, _| {
                app.request(ClientMessage::OpenLocal {
                    session_id: session_id.clone(),
                    path: path.clone(),
                })
            });
        })));
    }
    #[cfg(target_os = "linux")]
    {
        let uri = local_uri(&image.src)?;
        Some(tipped(button.on_click(move |_, _, cx| cx.open_url(&uri))))
    }
    #[cfg(not(target_os = "linux"))]
    super::pdf::outside_button(image)
}

#[cfg(target_os = "linux")]
pub(super) use native::Poster;
pub(super) use native::{VideoCard, full_button};

mod native {
    use super::super::*;
    use crate::{
        conversation::images::ConversationImage,
        media::video::Player,
        protocol::GenImage,
    };
    use gpui_kit_assets::IconName;
    use std::cell::RefCell;

    const WIDTH: f32 = 640.;
    const HEIGHT: f32 = 360.;
    thread_local! {
        // Live players by card key, so the card header's full screen button reaches the player below it.
        static PLAYERS: RefCell<HashMap<SharedString, WeakEntity<Player>>> = RefCell::new(HashMap::new());
    }

    #[derive(IntoElement)]
    pub(in crate::blocks::cards) struct VideoCard {
        pub key: SharedString,
        pub src: String,
        pub title: SharedString,
        pub poster: Option<ConversationImage>,
        pub dimensions: (f32, f32),
        pub duration: f64,
        pub desktop: WeakEntity<Desktop>,
        pub palette: Palette,
        pub in_gallery: bool,
        // The card header holds full screen and Open outside; without one the bar keeps full screen.
        pub header: bool,
    }

    fn picture_key(target: &Target, index: usize, in_gallery: bool) -> SharedString {
        format!(
            "video:{}:{}:{index}:{in_gallery}",
            target.session, target.id
        )
        .into()
    }

    impl VideoCard {
        pub(in crate::blocks::cards) fn picture(
            image: &GenImage,
            index: usize,
            title: SharedString,
            target: Target,
            palette: Palette,
            in_gallery: bool,
        ) -> impl IntoElement + use<> {
            let outside = super::session_file(image, &target);
            // The card header's extra menu (captions) also rides in the full screen header.
            let actions = super::super::captions_path(image).map(|path| {
                std::rc::Rc::new(move || super::super::captions_menu(path.clone(), palette)) as crate::media::video::FullActions
            });
            Picture(
                Self {
                    key: picture_key(&target, index, in_gallery),
                    src: image.src.clone(),
                    title,
                    poster: None,
                    dimensions: (WIDTH, HEIGHT),
                    duration: 0.,
                    desktop: target.desktop,
                    palette,
                    in_gallery,
                    header: !in_gallery,
                },
                outside,
                actions.filter(|_| !in_gallery),
            )
        }
    }

    // The show_image card header's full screen button for the single video below it.
    pub(in crate::blocks::cards) fn full_button(target: &Target) -> crate::theme::tooltip::Tip {
        let key = picture_key(target, 0, false);
        let button = Button::new("video-full")
            .small()
            .ghost()
            .cursor_pointer()
            .icon(IconName::Maximize)
            .accessibility_label(tr("Full screen"))
            .on_click(move |_, window, cx| {
                if let Some(player) =
                    PLAYERS.with(|players| players.borrow().get(&key).and_then(WeakEntity::upgrade))
                {
                    player.update(cx, |player, cx| player.toggle_full(window, cx));
                }
            });
        crate::theme::tooltip::Tip::new("video-full-tip", tr("Full screen"), button)
    }

    #[derive(IntoElement)]
    struct Picture(VideoCard, Option<(String, String)>, Option<crate::media::video::FullActions>);

    impl RenderOnce for Picture {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            self.0.mount(self.1, self.2, window, cx)
        }
    }

    impl RenderOnce for VideoCard {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            // Browser recordings are not session files.
            self.mount(None, None, window, cx)
        }
    }

    fn uri(src: String, desktop: &WeakEntity<Desktop>, cx: &App) -> String {
        if src.starts_with("/files/") {
            format!(
                "{}{}",
                live_frame::origin(desktop, cx).unwrap_or_default(),
                src
            )
        } else if Path::new(&src).is_absolute() {
            #[cfg(target_os = "linux")]
            {
                glib::filename_to_uri(&src, None)
                    .map(|uri| uri.to_string())
                    .unwrap_or_default()
            }
            #[cfg(not(target_os = "linux"))]
            {
                gpui::http_client::Url::from_file_path(src)
                    .map(String::from)
                    .unwrap_or_default()
            }
        } else {
            src
        }
    }

    impl VideoCard {
        fn mount(
            self,
            outside: Option<(String, String)>,
            actions: Option<crate::media::video::FullActions>,
            window: &mut Window,
            cx: &mut App,
        ) -> AnyElement {
            let key = self.key;
            let player = window.use_keyed_state(
                (ElementId::from("video-player"), key.clone()),
                cx,
                |window, cx| {
                    let uri = if outside.is_none()
                        && let Some(local) = super::local_uri(&self.src)
                    {
                        local
                    } else {
                        uri(self.src, &self.desktop, cx)
                    };
                    let mut player = Player::new(
                        uri,
                        self.title,
                        Some(self.desktop),
                        self.palette,
                        window,
                        cx,
                    );
                    player.outside = outside;
                    player.full_actions = actions;
                    player
                },
            );
            PLAYERS.with(|players| {
                let mut players = players.borrow_mut();
                players.retain(|_, v| v.upgrade().is_some());
                players.insert(key, player.downgrade());
            });
            player.update(cx, |player, _| {
                player.card(self.palette, self.in_gallery, self.header)
            });
            if player.read(cx).full {
                return div().w_full().aspect_ratio(16. / 9.).into_any_element();
            }
            player.into_any_element()
        }
    }

    #[cfg(target_os = "linux")]
    #[derive(IntoElement)]
    pub(in crate::blocks::cards) struct Poster(pub String, pub WeakEntity<Desktop>);
    #[cfg(target_os = "linux")]
    impl RenderOnce for Poster {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            let uri = uri(self.0, &self.1, cx);
            window.use_keyed_state(SharedString::from(uri.clone()), cx, |_, cx| {
                crate::media::video::Thumbnail::new(uri, cx)
            })
        }
    }
}
