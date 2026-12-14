use crate::{
    i18n::tr,
    protocol::{ClientMessage, ServerMessage},
    shell::Desktop,
    theme::{
        Palette,
        focus_overlay::{FocusMode, FocusOverlay, open_focus},
    },
};
use gpui::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, div, px, size,
};
use gpui_component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    input::{Input, InputState},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    fs,
    io::{self, Write as _},
    path::{Path, PathBuf},
};

#[derive(Clone, Serialize, Deserialize)]
struct Segment {
    text: String,
    start_ms: i64,
    end_ms: i64,
}

#[derive(Clone, Serialize, Deserialize)]
struct Transcript {
    duration_ms: i64,
    segments: Vec<Segment>,
}

thread_local! {
    // Open drafts waiting for the server's transcript, by file path.
    static PENDING: RefCell<Vec<(String, WeakEntity<Draft>)>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn draft_captions(path: PathBuf, palette: Palette, window: &mut Window, cx: &mut App) {
    let desktop = super::audio::dev_desktop(window, cx);
    let view = cx.new(|_| Draft { path, palette, desktop, transcript: None, edits: Vec::new(), status: None, waiting: false, saving: false });
    view.update(cx, |view, cx| view.load(window, cx));
    let closing = view.downgrade();
    open_focus(
        FocusOverlay::new(tr("Draft captions"), palette, FocusMode::Fixed(size(px(720.), px(420.))), move |_, _, _| view.clone())
            .on_close(move |_, _| PENDING.with_borrow_mut(|pending| pending.retain(|(_, draft)| *draft != closing))),
        window,
        cx,
    );
}

/// Routes the server's transcript to the draft that asked for it.
pub(crate) fn observe(message: &ServerMessage, window: &mut Window, cx: &mut App) -> bool {
    let ServerMessage::CaptionsDraft { path, duration_ms, segments, error } = message else {
        return false;
    };
    let drafts: Vec<_> = PENDING.with_borrow_mut(|pending| {
        let (done, rest) = std::mem::take(pending).into_iter().partition(|(at, _)| at == path);
        *pending = rest;
        done
    });
    for (_, draft) in drafts {
        let _ = draft.update(cx, |view, cx| {
            view.waiting = false;
            match (segments, error) {
                (Some(segments), None) => {
                    let transcript = Transcript {
                        duration_ms: duration_ms.unwrap_or(0.) as i64,
                        segments: segments.iter().map(|s| Segment { text: s.text.clone(), start_ms: s.start_ms as i64, end_ms: s.end_ms as i64 }).collect(),
                    };
                    if save_sidecars(&view.path, &transcript).is_err() {
                        view.status = Some(tr("Could not save draft captions").into());
                    }
                    view.show(transcript, window, cx);
                }
                _ => view.status = Some(error.clone().unwrap_or_else(|| tr("Could not transcribe the audio").into()).into()),
            }
            cx.notify();
        });
    }
    true
}

struct Draft {
    path: PathBuf,
    palette: Palette,
    desktop: Option<WeakEntity<Desktop>>,
    transcript: Option<Transcript>,
    edits: Vec<(Entity<InputState>, Entity<InputState>)>,
    status: Option<gpui::SharedString>,
    waiting: bool,
    saving: bool,
}

impl Draft {
    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match fs::read(sidecar(&self.path, ".draft.json")) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(transcript) => self.show(transcript, window, cx),
                Err(_) => self.request(cx),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => self.request(cx),
            Err(_) => self.status = Some(tr("Could not load the audio").into()),
        }
    }

    fn request(&mut self, cx: &mut Context<Self>) {
        let path = self.path.to_string_lossy().into_owned();
        let sent = self.desktop.as_ref().and_then(|desktop| {
            desktop.update(cx, |app, _| app.request(ClientMessage::CaptionsDraft { path: path.clone() })).ok()
        });
        if sent == Some(true) {
            self.waiting = true;
            let me = cx.entity().downgrade();
            PENDING.with_borrow_mut(|pending| pending.push((path, me)));
        } else {
            self.status = Some(tr("Could not transcribe the audio").into());
        }
    }

    fn show(&mut self, transcript: Transcript, window: &mut Window, cx: &mut Context<Self>) {
        self.edits = transcript.segments.iter().map(|segment| {
            let mut input = |ms: i64, cx: &mut Context<Self>| {
                cx.new(|cx| InputState::new(window, cx).default_value(format!("{:.3}", ms as f64 / 1000.)))
            };
            (input(segment.start_ms, cx), input(segment.end_ms, cx))
        }).collect();
        self.transcript = Some(transcript);
        cx.notify();
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(transcript) = self.transcript.as_mut() else {
            return;
        };
        let times: Option<Vec<_>> = self.edits.iter().map(|(start, end)| {
            let parse = |state: &Entity<InputState>| {
                let seconds = state.read(cx).value().trim().replace(',', ".").parse::<f64>().ok()?;
                let ms = (seconds * 1000.).round();
                (ms >= 0. && (transcript.duration_ms == 0 || ms <= transcript.duration_ms as f64)).then_some(ms as i64)
            };
            let (start, end) = (parse(start)?, parse(end)?);
            (start < end).then_some((start, end))
        }).collect();
        let Some(times) = times else {
            self.status = Some(tr("Check the caption times").into());
            cx.notify();
            return;
        };
        for (segment, (start, end)) in transcript.segments.iter_mut().zip(times) {
            segment.start_ms = start;
            segment.end_ms = end;
        }
        let (path, transcript) = (self.path.clone(), transcript.clone());
        self.status = None;
        self.saving = true;
        let task = cx.background_executor().spawn(async move { save_sidecars(&path, &transcript) });
        cx.spawn(async move |view, cx| {
            let status = if task.await.is_ok() { tr("Saved") } else { tr("Could not save draft captions") };
            let _ = view.update(cx, |view, cx| {
                view.saving = false;
                view.status = Some(status.into());
                cx.notify();
            });
        }).detach();
        cx.notify();
    }
}

impl Render for Draft {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = self.palette;
        let body = div().flex().flex_col().size_full().min_h_0().gap(px(10.)).p(px(16.));
        let Some(transcript) = &self.transcript else {
            let status = if self.waiting { tr("Transcribing…").into() } else { self.status.clone().unwrap_or_else(|| tr("Loading audio…").into()) };
            return body.child(div().id("draft-caption-progress").role(gpui::Role::Status).child(status));
        };
        if transcript.segments.is_empty() {
            return body.child(tr("No speech detected"));
        }
        let list = div().id("draft-caption-segments").flex_1().min_h_0().overflow_y_scroll()
            .children(transcript.segments.iter().zip(&self.edits).map(|(segment, (start, end))| {
                div().flex().items_center().gap(px(8.)).py(px(8.)).border_b_1().border_color(p.line)
                    .child(Input::new(start).w(px(79.)).readonly(self.saving).aria_label(tr("Start time (seconds)")))
                    .child(Input::new(end).w(px(79.)).readonly(self.saving).aria_label(tr("End time (seconds)")))
                    .child(div().flex_1().min_w_0().child(segment.text.clone()))
            }));
        body.child(list).child(
            div().flex().items_center().justify_between()
                .child(div().text_color(p.muted).children(self.status.clone()))
                .child(Button::new("save-draft-captions").primary().label(tr("Save")).disabled(self.saving)
                    .on_click(cx.listener(|view, _, _, cx| view.save(cx)))),
        )
    }
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut output = path.as_os_str().to_owned();
    output.push(suffix);
    output.into()
}

fn save_sidecars(path: &Path, transcript: &Transcript) -> io::Result<()> {
    let mut srt = Vec::new();
    for (index, segment) in transcript.segments.iter().enumerate() {
        writeln!(srt, "{}\n{} --> {}\n{}\n", index + 1, srt_time(segment.start_ms), srt_time(segment.end_ms), segment.text)?;
    }
    write_atomic(&sidecar(path, ".draft.srt"), &srt)?;
    write_atomic(&sidecar(path, ".draft.json"), &serde_json::to_vec_pretty(transcript)?)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = sidecar(path, ".part");
    fs::write(&temp, bytes)?;
    fs::rename(temp, path)
}

fn srt_time(ms: i64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1_000 % 60, ms % 1_000)
}
