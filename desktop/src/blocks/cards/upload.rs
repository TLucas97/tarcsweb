use crate::i18n::{tr, trf};
use super::*;
use crate::composer::AttachmentIssue;
use crate::protocol::{FileKind, Upload};
use gpui::{
    AppContext as _, Entity, ExternalPaths, Global, Image, PathPromptOptions, RenderOnce,
    SvgRenderer, Window,
};
use gpui_component::Disableable;
use gpui_kit_assets::IconName;
use std::path::PathBuf;
use std::{
    collections::VecDeque,
    io::Read,
    time::{Duration, Instant},
};

const MAX_FILES: usize = 10;
const MAX_PAYLOAD_BYTES: usize = 36_000_000;

pub(super) fn upload(
    prompt: &str,
    accept: &[String],
    result: Option<&ServerEvent>,
    partial: bool,
    target: Target,
    ctx: &BlockContext<'_>,
) -> AnyElement {
    let p = ctx.palette;
    let name = title(prompt, tr("Files"));
    if let Some(ServerEvent::ToolResult { error, uploads, .. }) = result {
        let body = if let Some(error) = error {
            let cancelled = error == "The user did not answer."
                || error.to_ascii_lowercase().contains("interrupt");
            message(
                p,
                if cancelled { tr("No files sent") } else { error },
                !cancelled,
            )
            .into_any_element()
        } else {
            let files = uploads.as_deref().unwrap_or_default();
            let count = files.len();
            div()
                .flex()
                .flex_col()
                .p(px(12.))
                .gap(px(6.))
                .child(muted(
                    p,
                    trf(if count == 1 { "{count} file sent" } else { "{count} files sent" }, &[("count", &count)]),
                ))
                .children(files.iter().map(|file| {
                    div()
                        .flex()
                        .justify_between()
                        .child(file.name.clone())
                        .child(muted(p, format!("{:.0} KB", file.bytes / 1024.)))
                }))
                .into_any_element()
        };
        return frame(
            p,
            ctx.text_scale,
            name,
            600.,
            UploadedBody { target, body },
            None,
        );
    }
    frame(
        p,
        ctx.text_scale,
        name,
        600.,
        UploadBody {
            target,
            accept: accept.to_vec(),
            partial,
            p,
            scale: ctx.text_scale,
        },
        None,
    )
}

#[derive(Default)]
struct UploadState {
    files: Vec<Upload>,
    busy: bool,
    sent: Option<(Instant, usize)>,
    error: Option<Vec<AttachmentIssue>>,
}

#[derive(Default)]
struct UploadDrafts(VecDeque<((String, String), Entity<UploadState>)>);

impl Global for UploadDrafts {}

pub(crate) fn observe_upload_notice(message: &str, cx: &mut App) {
    if !message.starts_with("Files not sent: ") {
        return;
    }
    let waiting = cx.try_global::<UploadDrafts>().and_then(|drafts| {
        let mut candidates = drafts
            .0
            .iter()
            .filter(|(_, draft)| draft.read(cx).sent.is_some());
        let (_, draft) = candidates.next()?;
        candidates.next().is_none().then(|| draft.clone())
    });
    if let Some(draft) = waiting {
        draft.update(cx, |draft, cx| {
            draft.sent = None;
            draft.error = Some(vec![AttachmentIssue::Server(message.to_owned())]);
            cx.notify();
        });
    }
}

#[derive(IntoElement)]
struct UploadedBody {
    target: Target,
    body: AnyElement,
}

impl RenderOnce for UploadedBody {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        if cx.has_global::<UploadDrafts>() {
            cx.global_mut::<UploadDrafts>()
                .0
                .retain(|((session, id), _)| {
                    session != &self.target.session || id != &self.target.id
                });
        }
        self.body
    }
}

#[derive(IntoElement)]
struct UploadBody {
    target: Target,
    accept: Vec<String>,
    partial: bool,
    p: Palette,
    scale: TextScale,
}

impl RenderOnce for UploadBody {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = self.p;
        if !cx.has_global::<UploadDrafts>() {
            cx.set_global(UploadDrafts::default());
        }
        let key = (self.target.session.clone(), self.target.id.clone());
        let drafts = &mut cx.global_mut::<UploadDrafts>().0;
        let state = drafts
            .iter()
            .position(|(id, _)| id == &key)
            .and_then(|index| drafts.remove(index))
            .map(|(_, state)| state)
            .unwrap_or_else(|| cx.new(|_| UploadState::default()));
        let drafts = &mut cx.global_mut::<UploadDrafts>().0;
        drafts.push_back((key, state.clone()));
        if drafts.len() > 10 {
            drafts.pop_front();
        }
        let _ = window;
        let draft = state.read(cx);
        let enabled =
            !self.partial && !draft.busy && draft.sent.is_none() && self.target.available(cx);
        let select = Button::new("choose-files").cursor_pointer()
            .label(tr("Choose files"))
            .disabled(!enabled || draft.files.len() >= MAX_FILES)
            .on_click({
                let accept = self.accept.clone();
                let state = state.clone();
                move |_, _, cx| {
                    let limit = MAX_FILES.saturating_sub(state.read(cx).files.len());
                    if limit == 0 || state.read(cx).busy {
                        return;
                    }
                    let options = PathPromptOptions {
                        files: true,
                        directories: false,
                        multiple: limit > 1,
                        prompt: Some(tr("Choose files").into()),
                    };
                    let picker = cx.prompt_for_paths(options);
                    state.update(cx, |state, cx| {
                        state.busy = true;
                        state.error = None;
                        cx.notify();
                    });
                    let accept = accept.clone();
                    let read = state.downgrade();
                    let executor = cx.background_executor().clone();
                    let svg = cx.svg_renderer();
                    cx.spawn(async move |cx| {
                        let result =
                            match picker.await {
                                Ok(Ok(Some(paths))) => executor
                                    .spawn(async move { read_uploads(paths, &accept, limit, &svg) })
                                    .await,
                                Ok(Ok(None)) => (vec![], vec![]),
                                _ => (vec![], vec![AttachmentIssue::Message("The file picker could not open.")]),
                            };
                        let _ = read.update(cx, |state, cx| {
                            state.files.extend(result.0);
                            state.busy = false;
                            state.error = (!result.1.is_empty()).then_some(result.1);
                            cx.notify();
                        });
                    })
                    .detach();
                }
            });
        let action = |send_files: bool| {
            let state = state.clone();
            let target = self.target.clone();
            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut App| {
                let draft = state.read(cx);
                if draft.sent.is_some() || draft.busy || send_files && draft.files.is_empty() {
                    return;
                }
                if send_files
                    && draft.files.iter().map(|f| f.data.len()).sum::<usize>() > MAX_PAYLOAD_BYTES
                {
                    state.update(cx, |state, cx| {
                        state.error = Some(vec![AttachmentIssue::Message("These files are too large to send together. Remove some and try again.")]);
                        cx.notify();
                    });
                    return;
                }
                let files = send_files.then(|| draft.files.clone());
                let count = files.as_ref().map_or(0, Vec::len);
                let accepted = target.send(cx, |session_id, id| ClientMessage::UploadAnswer {
                    session_id,
                    id,
                    files,
                });
                state.update(cx, |state, cx| {
                    state.error =
                        (!accepted).then(|| vec![AttachmentIssue::Message("Not connected. Try again in a moment.")]);
                    cx.notify();
                    if !accepted {
                        return;
                    }
                    let sent = Instant::now();
                    state.sent = Some((sent, count));
                    let desktop = target.desktop.clone();
                    cx.spawn(async move |upload, cx| {
                        loop {
                            cx.background_executor().timer(Duration::from_secs(1)).await;
                            let connected = desktop
                                .read_with(cx, |app, _| app.store.connected())
                                .unwrap_or(false);
                            let waiting = upload
                                .update(cx, |upload, cx| {
                                    if upload.sent != Some((sent, count)) {
                                        return false;
                                    }
                                    if connected && sent.elapsed() < Duration::from_secs(60) {
                                        return true;
                                    }
                                    upload.sent = None;
                                    upload.error = Some(vec![AttachmentIssue::Message(
                                        if connected {
                                            "No answer from the server. Try again."
                                        } else {
                                            "Connection lost. Try again."
                                        },
                                    )]);

                                    cx.notify();
                                    false
                                })
                                .unwrap_or(false);
                            if !waiting {
                                break;
                            }
                        }
                    })
                    .detach();
                });
            }
        };
        div()
            .p(px(12.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(px(18. * self.scale.multiplier()))
            .when(!self.accept.is_empty(), |el| {
                el.child(muted(p, trf("Accepted: {types}", &[("types", &self.accept.join(", "))])))
            })
            .when_some(draft.sent, |el, (_, count)| {
                el.child(muted(
                    p,
                    if count == 0 {
                        tr("Cancelling…").into()
                    } else {
                        trf(
                            if count == 1 { "Sending {n} file…" } else { "Sending {n} files…" },
                            &[("n", &count)],
                        )
                    },
                ))
            })
            .when(draft.busy, |el| el.child(muted(p, tr("Reading files…"))))
            .children(
                draft
                    .error
                    .as_ref()
                    .map(|issues| muted(p, issues.iter().map(AttachmentIssue::display).collect::<Vec<_>>().join(". ")).text_color(p.red)),
            )
            .children(draft.files.iter().enumerate().map(|(i, file)| {
                let state = state.clone();
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(div().min_w_0().child(file.name.clone()))
                    .child(
                        Button::new(("remove", i)).cursor_pointer()
                            .icon(IconName::Close)
                            .accessibility_label(tr("Remove"))
                            .tooltip(tr("Remove"))
                            .small()
                            .ghost()
                            .disabled(!enabled)
                            .on_click(move |_, _, cx| {
                                state.update(cx, |state, cx| {
                                    if i < state.files.len() {
                                        state.files.remove(i);
                                        cx.notify();
                                    }
                                })
                            }),
                    )
            }))
            .when(draft.sent.is_none(), |el| {
                let drop_state = state.clone();
                let accept = self.accept.clone();
                el.child(
                    div()
                        .id("upload-drop-zone")
                        .flex()
                        .flex_wrap()
                        .justify_end()
                        .items_center()
                        .gap(px(8.))
                        .child(muted(p, tr("Drop files here, or")))
                        .child(select)
                        .when(enabled, |el| {
                            el.border_1()
                                .border_color(p.line)
                                .rounded(px(8.))
                                .p(px(8.))
                                .drag_over::<ExternalPaths>(move |style, _, _, _| {
                                    style.border_color(p.accent)
                                })
                                .on_drop(move |paths: &ExternalPaths, _, cx| {
                                    let limit =
                                        MAX_FILES.saturating_sub(drop_state.read(cx).files.len());
                                    if drop_state.read(cx).busy || limit == 0 {
                                        return;
                                    }
                                    let paths = paths.paths().to_vec();
                                    let accept = accept.clone();
                                    drop_state.update(cx, |state, cx| {
                                        state.busy = true;
                                        cx.notify();
                                    });
                                    let read = drop_state.downgrade();
                                    let svg = cx.svg_renderer();
                                    let task = cx.background_executor().spawn(async move {
                                        read_uploads(paths, &accept, limit, &svg)
                                    });
                                    cx.spawn(async move |cx| {
                                        let (files, errors) = task.await;
                                        let _ = read.update(cx, |state, cx| {
                                            state.files.extend(files);
                                            state.busy = false;
                                            state.error = (!errors.is_empty()).then_some(errors);
                                            cx.notify();
                                        });
                                    })
                                    .detach();
                                })
                        })
                        .child(div().flex_1())
                        .child(
                            Button::new("cancel-upload").cursor_pointer()
                                .label(tr("Cancel"))
                                .ghost()
                                .disabled(!enabled)
                                .on_click(action(false)),
                        )
                        .child(
                            Button::new("send-upload").cursor_pointer()
                                .label(tr("Send files"))
                                .primary()
                                .disabled(!enabled || draft.files.is_empty())
                                .on_click(action(true)),
                        ),
                )
            })
    }
}

fn read_uploads(
    paths: Vec<PathBuf>,
    accept: &[String],
    limit: usize,
    svg: &SvgRenderer,
) -> (Vec<Upload>, Vec<AttachmentIssue>) {
    let mut files = Vec::new();
    let mut errors = Vec::new();
    if paths.len() > limit {
        errors.push(AttachmentIssue::Limit {
            max: MAX_FILES,
            count: paths.len() - limit,
        });
    }
    for path in paths.into_iter().take(limit) {
        match read_upload(&path, accept, svg) {
            Ok(file) => files.push(file),
            Err(error) => errors.push(error),
        }
    }
    (files, errors)
}

fn read_upload(path: &Path, accept: &[String], svg: &SvgRenderer) -> Result<Upload, AttachmentIssue> {
    let mut name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or(AttachmentIssue::Message("The file name could not be read"))?
        .to_owned();
    if name.encode_utf16().count() > 300 {
        return Err(AttachmentIssue::file("{name} has a long file name", &name));
    }
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = crate::composer::image_format(&extension);
    let (mut mime, kind, max) = match extension.as_str() {
        _ if format.is_some() => (format.unwrap().mime_type(), FileKind::Image, 24_000_000),
        "pdf" => ("application/pdf", FileKind::Pdf, 20_000_000),
        "json" => ("application/json", FileKind::Text, 1_500_000),
        "csv" => ("text/csv", FileKind::Text, 1_500_000),
        "md" | "markdown" => ("text/markdown", FileKind::Text, 1_500_000),
        "html" | "htm" => ("text/html", FileKind::Text, 1_500_000),
        _ => ("text/plain", FileKind::Text, 1_500_000),
    };
    let name_lower = name.to_ascii_lowercase();
    if !accept.is_empty()
        && !accept.iter().any(|allowed| {
            if allowed.starts_with('.') {
                name_lower.ends_with(allowed)
            } else if let Some(prefix) = allowed.strip_suffix('*') {
                mime.starts_with(prefix)
            } else {
                mime == allowed
            }
        })
    {
        return Err(AttachmentIssue::file("{name} is not an accepted file type", &name));
    }
    let file = std::fs::File::open(path).map_err(|_| AttachmentIssue::file("{name} could not be read", &name))?;
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(AttachmentIssue::file("{name} is not a regular file", &name));
    }
    let mut bytes = Vec::new();
    file.take(max + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| AttachmentIssue::file("{name} could not be read", &name))?;
    if bytes.len() as u64 > max {
        return Err(AttachmentIssue::file("{name} is too large", &name));
    }
    let data = if let Some(format) = format {
        if bytes.is_empty() {
            return Err(AttachmentIssue::file("{name} is empty", &name));
        }
        let image = Image::from_bytes(format, bytes);
        let converted = crate::composer::prepare_upload_image(&image, svg)
            .ok_or_else(|| AttachmentIssue::file("{name} could not be decoded or resized", &name))?;
        if let Some(converted) = converted {
            name = format!(
                "{}.png",
                name.rsplit_once('.')
                    .map_or(name.as_str(), |(stem, _)| stem)
            );
            mime = "image/png";
            encode_bytes(&converted.bytes)
        } else {
            encode_bytes(&image.bytes)
        }
    } else if matches!(kind, FileKind::Text) {
        if bytes.iter().take(8192).any(|b| *b == 0) {
            return Err(AttachmentIssue::file("{name} is not a text file", &name));
        }
        String::from_utf8(bytes).map_err(|_| AttachmentIssue::file("{name} is not a UTF-8 text file", &name))?
    } else {
        if bytes.is_empty() {
            return Err(AttachmentIssue::file("{name} is empty", &name));
        }
        encode_bytes(&bytes)
    };
    Ok(Upload {
        name,
        kind,
        mime: mime.into(),
        data,
    })
}

fn encode_bytes(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let a = group[0];
        let b = group.get(1).copied().unwrap_or(0);
        let c = group.get(2).copied().unwrap_or(0);
        encoded.push(ALPHABET[(a >> 2) as usize] as char);
        encoded.push(ALPHABET[((a & 3) << 4 | b >> 4) as usize] as char);
        encoded.push(if group.len() > 1 {
            ALPHABET[((b & 15) << 2 | c >> 6) as usize] as char
        } else {
            '='
        });
        encoded.push(if group.len() > 2 {
            ALPHABET[(c & 63) as usize] as char
        } else {
            '='
        });
    }
    encoded
}
