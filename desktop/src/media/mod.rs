//! Native media: video, audio, image comparison and PDF review.
//! Each submodule has one owner; this file only holds what they share.

pub(crate) mod audio;
pub(crate) mod captions;
pub(crate) mod compare;
pub(crate) mod pdf;
pub(crate) mod transcribe;
pub(crate) mod video;

use crate::{protocol::ReviewAnchor, shell::Desktop};
use gpui::{App, WeakEntity, Window};
use std::rc::Rc;

pub(crate) type AnchorSink = Rc<dyn Fn(Vec<ReviewAnchor>, &mut Window, &mut App)>;

#[derive(Clone, Default)]
pub(crate) enum AnchorTarget {
    #[default]
    Composer,
    Sink(AnchorSink),
    Disabled,
}

/// Sends an anchor to the composer: the contract JSON rides in a quote chip, the readable label goes into the message.
pub(crate) fn attach_anchor(
    desktop: &WeakEntity<Desktop>,
    asset: &str,
    label: &str,
    anchors: &[ReviewAnchor],
    window: &mut Window,
    cx: &mut App,
) {
    let json = serde_json::to_string(anchors).unwrap_or_default();
    let note = format!("{asset} · {label}");
    let text = format!("{note}\nanchors: {json}");
    let _ = desktop.update(cx, |desktop, cx| {
        desktop.attach_transcript_quote(text, Some(&note), window, cx)
    });
}

/// Capture hook: `TARCSWEB_GPUI_OPEN=media:<kind>:<arg>` opens one surface once the window is up.
pub(crate) fn open_dev_hook(window: &mut Window, cx: &mut App) {
    let Ok(hook) = std::env::var("TARCSWEB_GPUI_OPEN") else { return };
    let Some(rest) = hook.strip_prefix("media:") else { return };
    let (kind, arg) = rest.split_once(':').unwrap_or((rest, ""));
    match kind {
        "video" => video::open_dev(arg, window, cx),
        "audio" => audio::open_dev(arg, window, cx),
        "compare" => compare::open_dev(arg, window, cx),
        "pdf" => pdf::open_dev(arg, window, cx),
        _ => {}
    }
}
