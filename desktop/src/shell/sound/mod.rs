mod clips;

use super::Desktop;
use crate::{
    conversation::ReplyListen,
    i18n::tr,
    protocol::{
        AgentRowKind, AgentState, ClientMessage, ClientMessageVoiceCancelKind, DockState, Panel,
        ProcState, ServerEvent, ServerMessage, SessionSummary, TerminalSession, ToolDetail, VoiceState,
    },
    state::ConnectionState,
};
use clips::{Clip, Line};
use gpui::{Context, Window};
use rodio::{Decoder, OutputStream, OutputStreamBuilder, Sink, Source as _};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io::Cursor,
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

const HUM_AFTER: Duration = Duration::from_secs(40);
const HUM_EVERY: Duration = Duration::from_secs(7);
const GATHER: Duration = Duration::from_millis(1500);
const LINE_GAP: Duration = Duration::from_secs(8);
const NAME_WAIT: Duration = Duration::from_secs(4);
const NAME_GAP: Duration = Duration::from_millis(150);
const RECAP_ACK_WAIT: Duration = Duration::from_secs(5);
const RECAP_MAX_BYTES: usize = 18 << 20;

fn read_reply_recap(port: u16, path: &str) -> Option<Vec<u8>> {
    let id = path.strip_prefix("/files/voice/")?.strip_suffix(".wav")?;
    if id.len() != 36 || !id.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-') {
        return None;
    }
    let output = Command::new("curl")
        .args(["-q", "--silent", "--fail", "--noproxy", "*", "--connect-timeout", "2",
            "--max-time", "10", "--max-filesize"])
        .arg(RECAP_MAX_BYTES.to_string())
        .arg(format!("http://127.0.0.1:{port}{path}"))
        .output()
        .ok()?;
    (output.status.success() && output.stdout.len() <= RECAP_MAX_BYTES).then_some(output.stdout)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SoundBus {
    Work,
    Voice,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum WorkSound {
    Off,
    Random,
    #[default]
    Classic,
    PadDrift,
    LofiKeys,
    RobotPlinks,
    RainTones,
    HumEvolved,
    #[serde(rename = "beta-pulse-120")]
    BetaPulse120,
    AirportLoops,
    RobotWorkshop,
}

impl WorkSound {
    const SOUNDSCAPES: [Self; 8] = [
        Self::PadDrift,
        Self::LofiKeys,
        Self::RobotPlinks,
        Self::RainTones,
        Self::HumEvolved,
        Self::BetaPulse120,
        Self::AirportLoops,
        Self::RobotWorkshop,
    ];
    pub const CHOICES: [Self; 11] = [
        Self::Off,
        Self::Random,
        Self::Classic,
        Self::PadDrift,
        Self::LofiKeys,
        Self::RobotPlinks,
        Self::RainTones,
        Self::HumEvolved,
        Self::BetaPulse120,
        Self::AirportLoops,
        Self::RobotWorkshop,
    ];

    pub fn label(self) -> &'static str {
        tr(match self {
            Self::Off => "Off",
            Self::Random => "Random",
            Self::Classic => "Classic hum",
            Self::PadDrift => "Drifting pad",
            Self::LofiKeys => "Lo-fi keys",
            Self::RobotPlinks => "Robot plinks",
            Self::RainTones => "Rain and bells",
            Self::HumEvolved => "Steady hum",
            Self::BetaPulse120 => "Soft arpeggio",
            Self::AirportLoops => "Piano loops",
            Self::RobotWorkshop => "Robot workshop",
        })
    }

    pub fn hint(self) -> &'static str {
        tr(match self {
            Self::Off => "Nothing plays while agents work.",
            Self::Random => "A different soundscape each time a long turn starts.",
            Self::Classic => "A short hum every few seconds during long turns.",
            _ => "A quiet loop during long turns.",
        })
    }

    pub fn is_soundscape(self) -> bool {
        Self::SOUNDSCAPES.contains(&self)
    }

    fn clip(self) -> Option<&'static [u8]> {
        Some(match self {
            Self::PadDrift => include_bytes!("focus/pad-drift.mp3"),
            Self::LofiKeys => include_bytes!("focus/lofi-keys.mp3"),
            Self::RobotPlinks => include_bytes!("focus/robot-plinks.mp3"),
            Self::RainTones => include_bytes!("focus/rain-tones.mp3"),
            Self::HumEvolved => include_bytes!("focus/hum-evolved.mp3"),
            Self::BetaPulse120 => include_bytes!("focus/beta-pulse-120.mp3"),
            Self::AirportLoops => include_bytes!("focus/airport-loops.mp3"),
            Self::RobotWorkshop => include_bytes!("focus/robot-workshop.mp3"),
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Options {
    pub work: WorkSound,
    pub voice: bool,
    pub effects: bool,
    pub work_volume: u8,
    pub voice_volume: u8,
}

impl Options {
    fn gain(self, bus: SoundBus) -> f32 {
        let percent = match bus {
            SoundBus::Work => self.work_volume,
            SoundBus::Voice => self.voice_volume,
        };
        1.6 * (f32::from(percent.min(100)) / 100.).powi(2)
    }

    fn recap_gain(self) -> f32 {
        (self.gain(SoundBus::Voice) / (1.6 * 0.6_f32.powi(2))).min(1.)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Urgent {
    Permission,
    Question,
    Error,
    Elsewhere,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) struct Name {
    pub text: String,
    pub glitch: bool,
}

struct Finish {
    key: String,
    kind: Line,
    glitch: bool,
    name: Option<Name>,
}

struct Spoken {
    name: Name,
    at: Instant,
    expires: Instant,
}

#[derive(Default)]
struct Playback {
    stream: Option<OutputStream>,
    hum: Option<Sink>,
    bed: Option<Sink>,
    voice: Option<Sink>,
    name: Option<Sink>,
    recap: Option<Sink>,
    effects: Vec<Sink>,
    preview: Option<(SoundBus, Sink)>,
    /// When the last one-shot sound should end.
    until: Option<Instant>,
    /// When every sink was first seen empty.
    quiet: Option<Instant>,
}

/// Covers device latency after the last sample leaves the mixer.
const RELEASE_GRACE: Duration = Duration::from_millis(500);

impl Playback {
    /// Closes the stream once nothing plays, since an open PipeWire stream costs CPU while idle.
    /// Returns when to look again while a one-shot sound may still be playing.
    fn release(&mut self, now: Instant) -> Option<Instant> {
        if self.stream.is_none() || self.bed.is_some() {
            return None;
        }
        let playing = [&self.hum, &self.voice, &self.name, &self.recap]
            .into_iter()
            .flatten()
            .chain(&self.effects)
            .chain(self.preview.as_ref().map(|(_, sink)| sink))
            .any(|sink| !sink.empty());
        if playing {
            self.quiet = None;
            return Some(self.until.filter(|until| *until > now).unwrap_or(now + Duration::from_millis(500)));
        }
        // An empty sink may still have samples in the device buffer, so close only after a grace period.
        let close_at = (*self.quiet.get_or_insert(now) + RELEASE_GRACE).max(self.until.unwrap_or(now));
        if now < close_at {
            return Some(close_at);
        }
        self.stream = None;
        self.until = None;
        self.quiet = None;
        None
    }

    fn play<T: AsRef<[u8]> + Send + Sync + 'static>(
        &mut self,
        bytes: T,
        label: &str,
        bus_gain: f32,
        gain: f32,
        speed: f32,
    ) -> Option<(Duration, Option<Sink>)> {
        let source = Decoder::try_from(Cursor::new(bytes)).ok()?;
        let duration = source
            .total_duration()
            .unwrap_or(Duration::from_secs(2))
            .div_f32(speed);
        if std::env::var_os("TARCSWEB_GPUI_AUDIO_TRACE").is_some() {
            let decoded = source.count();
            eprintln!(
                "audio: {label}, {decoded} samples, gain {:.3}",
                gain * bus_gain
            );
            return Some((duration, None));
        }
        let sink = self.sink(bus_gain)?;
        sink.set_speed(speed);
        sink.append(source.amplify(gain));
        let end = Instant::now() + duration + Duration::from_millis(100);
        self.until = Some(self.until.map_or(end, |until| until.max(end)));
        Some((duration, Some(sink)))
    }

    fn sink(&mut self, volume: f32) -> Option<Sink> {
        if self.stream.is_none() {
            self.stream = OutputStreamBuilder::open_default_stream().ok();
        }
        let sink = Sink::connect_new(self.stream.as_ref()?.mixer());
        sink.set_volume(volume);
        Some(sink)
    }

    fn play_bed(&mut self, sound: WorkSound, volume: f32) -> Option<Sink> {
        let source = Decoder::new_looped(Cursor::new(sound.clip()?)).ok()?;
        let sink = self.sink(volume)?;
        sink.append(source.amplify(0.34));
        Some(sink)
    }

    fn volumes(&self, options: Options) {
        for sink in self.hum.iter() {
            sink.set_volume(options.gain(SoundBus::Work));
        }
        for sink in self
            .voice
            .iter()
            .chain(self.name.iter())
            .chain(&self.effects)
        {
            sink.set_volume(options.gain(SoundBus::Voice));
        }
        if let Some((bus, sink)) = &self.preview {
            sink.set_volume(options.gain(*bus));
        }
        if let Some(sink) = &self.recap {
            sink.set_volume(options.recap_gain());
        }
    }
}

struct ReplyRecap {
    session: String,
    reply: String,
    source: String,
    id: Option<String>,
    phase: RecapPhase,
}

enum RecapPhase {
    Requested(Instant),
    Preparing,
    Downloading,
    CapturePreparing(Instant),
    Ready { clip: Arc<[u8]>, end: Option<Instant> },
}

const CAPTURE_RECAP_LENGTH: Duration = Duration::from_millis(1800);

#[derive(Default)]
pub(super) struct Audio {
    player: Playback,
    options: Options,
    active: bool,
    pub speaker: bool,
    pub kokoro: bool,
    working: bool,
    since: HashMap<String, Instant>,
    next_hum: Option<Instant>,
    low_hum: bool,
    last_bed: Option<WorkSound>,
    gathered: Vec<Finish>,
    gather_due: Option<Instant>,
    last_line: Option<(Instant, bool)>,
    speaking_until: Option<Instant>,
    spoken: Option<Spoken>,
    names: VecDeque<(Name, Arc<[u8]>)>,
    asks: HashMap<Name, Instant>,
    pub requests: Vec<Name>,
    preview: Option<(SoundBus, Instant)>,
    preview_work: Option<WorkSound>,
    call_preview_usable: bool,
    call_preview: Option<(String, Option<String>)>,
    recap: Option<ReplyRecap>,
}

impl Audio {
    pub fn configure(&mut self, options: Options, active: bool, now: Instant) {
        if options.work != self.options.work {
            self.next_hum = None;
            self.player.hum = None;
            self.player.bed = None;
        }
        self.options = options;
        self.active = active;
        self.player.volumes(options);
        if !active || !self.speaker {
            self.next_hum = None;
            self.low_hum = false;
            self.silence_voice();
            self.player.hum = None;
            self.player.bed = None;
        } else {
            if !options.voice {
                self.silence_voice();
            }
            if options.work == WorkSound::Off {
                self.next_hum = None;
                self.player.hum = None;
            } else if self.working && self.next_hum.is_none() && self.player.bed.is_none() {
                self.next_hum = Some(now + HUM_AFTER);
            }
        }
        if !active {
            self.stop_preview();
            self.player = Playback::default();
        }
        if !options.effects {
            self.player.effects.clear();
        }
    }

    fn silence_voice(&mut self) {
        self.gathered.clear();
        self.gather_due = None;
        self.spoken = None;
        self.requests.clear();
        self.player.voice = None;
        self.player.name = None;
        self.speaking_until = None;
    }

    pub fn disconnected(&mut self) {
        self.speaker = false;
        self.kokoro = false;
        self.call_preview_usable = false;
        self.call_preview = None;
        self.stop_preview();
        self.clear_recap();
        self.silence_voice();
        self.names.clear();
        self.asks.clear();
        self.next_hum = None;
        self.player.hum = None;
        self.player.bed = None;
    }

    pub fn roster(
        &mut self,
        old: &[SessionSummary],
        new: &[SessionSummary],
        current: Option<&str>,
        watching: bool,
        now: Instant,
    ) {
        self.working = new
            .iter()
            .any(|row| row.state == DockState::Working || row.background);
        if !self.working {
            self.next_hum = None;
            self.player.hum = None;
            self.player.bed = None;
            self.low_hum = false;
        }
        let before: HashMap<_, _> = old.iter().map(|row| (row.id.as_str(), row)).collect();
        self.since
            .retain(|id, _| new.iter().any(|row| &row.id == id));
        for row in new {
            let Some(was) = before.get(row.id.as_str()) else {
                continue;
            };
            if was.state != DockState::Working && row.state == DockState::Working {
                self.since.insert(row.id.clone(), now);
            }
            let selected = current == Some(row.id.as_str());
            let name = row.spoken.as_deref().unwrap_or_else(|| {
                if row
                    .group
                    .as_ref()
                    .is_some_and(|group| group.main_id != row.id)
                {
                    ""
                } else {
                    &row.name
                }
            });
            if row.needs_you && !was.needs_you && !selected {
                self.urgent(Urgent::Elsewhere, name, now);
            } else if was.state == DockState::Working
                && matches!(row.state, DockState::Done | DockState::Idle)
            {
                let long = self
                    .since
                    .remove(&row.id)
                    .is_none_or(|start| now.duration_since(start) >= HUM_AFTER);
                if long && !(selected && watching) {
                    self.finish(
                        format!("turn:{}", row.id),
                        if selected { Line::Turn } else { Line::Tab },
                        name,
                        now,
                    );
                }
            } else if was.background && !row.background && !selected {
                self.finish(format!("turn:{}", row.id), Line::Tab, name, now);
            }
        }
    }

    pub fn panel(
        &mut self,
        before: &Panel,
        agents: &[crate::protocol::AgentRow],
        procs: &[crate::protocol::ProcRow],
        now: Instant,
    ) {
        for agent in agents.iter().filter(|a| {
            !a.main
                && a.parent.is_none()
                && !matches!(a.state, AgentState::Running | AgentState::Waiting)
        }) {
            if before.agents.iter().any(|old| {
                old.id == agent.id && matches!(old.state, AgentState::Running | AgentState::Waiting)
            }) {
                let kind = if agent.kind == AgentRowKind::Codex {
                    Line::Codex
                } else {
                    Line::Sub
                };
                self.finish(
                    format!("agent:{}", agent.id),
                    kind,
                    agent.spoken.as_deref().unwrap_or(""),
                    now,
                );
            }
        }
        for proc in procs.iter().filter(|p| p.state != ProcState::Running) {
            if before
                .procs
                .iter()
                .any(|old| old.id == proc.id && old.state == ProcState::Running)
            {
                self.finish(
                    format!("process:{}", proc.id),
                    Line::Job,
                    proc.label.as_deref().unwrap_or(&proc.command),
                    now,
                );
            }
        }
    }

    pub fn terminal(
        &mut self,
        before: &[TerminalSession],
        after: &[TerminalSession],
        now: Instant,
    ) {
        if let Some(row) = after.iter().find(|row| {
            row.asks.iter().any(|ask| {
                !before
                    .iter()
                    .any(|other| other.asks.iter().any(|old| old.id == ask.id))
            })
        }) {
            self.urgent(Urgent::Elsewhere, row.name.as_deref().unwrap_or(""), now);
        }
    }

    fn request_name(&mut self, text: &str, glitch: bool, now: Instant) -> Option<Name> {
        if !self.kokoro {
            return None;
        }
        let text = text
            .split_whitespace()
            .filter(|word| {
                !word.starts_with('-')
                    && !word.contains([
                        '/', '\\', '@', '$', '%', '^', '&', '*', '=', '<', '>', '{', '}', '[', ']',
                        '(', ')', '`', '|', '~', ';',
                    ])
            })
            .filter(|word| {
                !(word.len() >= 6
                    && word.bytes().any(|b| b.is_ascii_digit())
                    && word.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-'))
            })
            .flat_map(|word| word.split(['-', '_']))
            .map(|word| word.trim_matches(|ch: char| !ch.is_alphanumeric()))
            .filter(|word| !word.is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(96)
            .collect::<String>();
        if text.is_empty() {
            return None;
        }
        let name = Name { text, glitch };
        self.asks
            .retain(|_, at| now.duration_since(*at) < Duration::from_secs(30));
        if !self.names.iter().any(|(cached, _)| *cached == name)
            && !self.asks.contains_key(&name)
            && self.asks.len() < 30
        {
            self.asks.insert(name.clone(), now);
            self.requests.push(name.clone());
        }
        Some(name)
    }

    pub fn expects_name(&self, name: &Name) -> bool {
        self.speaker && self.active && self.asks.contains_key(name)
    }

    pub fn name_ready(&mut self, name: Name, bytes: Option<Vec<u8>>) {
        if self.asks.remove(&name).is_some()
            && let Some(bytes) = bytes
        {
            self.names.push_front((name, bytes.into()));
            self.names.truncate(30);
        }
    }

    fn finish(&mut self, key: String, kind: Line, name: &str, now: Instant) {
        if !self.active
            || !self.options.voice
            || !self.speaker
            || self.gathered.len() >= 100
            || self.gathered.iter().any(|done| done.key == key)
        {
            return;
        }
        let glitch = rand::random_bool(0.6);
        let name = if self.gathered.is_empty() && kind != Line::Turn {
            self.request_name(name, glitch, now)
        } else {
            None
        };
        self.gathered.push(Finish {
            key,
            kind,
            glitch,
            name,
        });
        self.gather_due.get_or_insert(now + GATHER);
    }

    pub fn urgent(&mut self, kind: Urgent, name: &str, now: Instant) {
        if !self.active || !self.speaker {
            return;
        }
        self.gather_due = None;
        self.gathered.clear();
        self.spoken = None;
        self.player.name = None;
        if self.options.voice
            && self
                .last_line
                .is_none_or(|(last, _)| now.duration_since(last) >= LINE_GAP)
        {
            let line = match kind {
                Urgent::Permission => Line::Perm,
                Urgent::Question => Line::Question,
                Urgent::Error => Line::Error,
                Urgent::Elsewhere => Line::Elsewhere,
            };
            let glitch = rand::random_bool(0.6);
            let name = self.request_name(name, glitch, now);
            self.say(line.clip(glitch, None), true, name, now);
        } else if !matches!(kind, Urgent::Error) {
            self.effect(clips::NEEDS, 0.45);
        }
    }

    pub fn sent(&mut self) {
        self.effect(clips::SENT, 0.4);
    }

    // A link note arrived; it follows the effects switch like the web chime.
    pub fn link_note(&mut self) {
        self.effect(clips::NEEDS, 0.3);
    }

    fn effect(&mut self, clip: Clip, gain: f32) {
        if self.active && self.options.effects {
            self.player.effects.retain(|sink| !sink.empty());
            if let Some((_, Some(sink))) = self.player.play(
                clip.bytes,
                clip.label,
                self.options.gain(SoundBus::Voice),
                gain,
                1.,
            ) {
                self.player.effects.push(sink);
            }
        }
    }

    fn say(&mut self, clip: Clip, urgent: bool, name: Option<Name>, now: Instant) {
        self.player.hum = None;
        self.player.name = None;
        self.last_line = Some((now, urgent));
        let Some((duration, sink)) = self.player.play(
            clip.bytes,
            clip.label,
            self.options.gain(SoundBus::Voice),
            0.55,
            1.,
        ) else {
            return;
        };
        self.player.voice = sink;
        self.speaking_until = Some(now + duration + Duration::from_millis(600));
        self.spoken = name.map(|name| Spoken {
            name,
            at: now + duration + NAME_GAP,
            expires: now + duration + NAME_WAIT,
        });
    }

    fn say_finishes(&mut self, now: Instant) {
        self.gather_due = None;
        let all = !self.working;
        if let Some((last, urgent)) = self.last_line
            && now < last + LINE_GAP
        {
            if all && !urgent {
                self.gather_due = Some(last + LINE_GAP);
            } else {
                self.gathered.clear();
            }
            return;
        }
        let mut done = std::mem::take(&mut self.gathered);
        if done.iter().any(|done| done.kind == Line::Turn) {
            done.retain(|done| matches!(done.kind, Line::Turn | Line::Tab));
        }
        match done.as_slice() {
            [] => (),
            [one] if !all || one.kind != Line::Turn => self.say(
                one.kind.clip(one.glitch, None),
                false,
                one.name.clone(),
                now,
            ),
            _ if all => self.say(
                Line::All.clip(rand::random_bool(0.6), None),
                false,
                None,
                now,
            ),
            bunch => {
                let first = bunch[0].kind;
                let line = if bunch.iter().all(|item| item.kind == first) {
                    first.group()
                } else {
                    Line::Tasks
                };
                self.say(
                    line.clip(rand::random_bool(0.6), Some(bunch.len())),
                    false,
                    None,
                    now,
                );
            }
        }
    }

    fn toggle_preview(&mut self, bus: SoundBus, choice: Option<WorkSound>, now: Instant) -> bool {
        let stop =
            self.preview.is_some_and(|(playing, _)| playing == bus) && self.preview_work == choice;
        self.stop_preview();
        if stop {
            return true;
        }
        let work = choice.unwrap_or(self.options.work);
        let sound = if matches!(work, WorkSound::Off | WorkSound::Random) {
            self.last_bed.unwrap_or(WorkSound::PadDrift)
        } else {
            work
        };
        self.player.hum = None;
        if bus == SoundBus::Work && sound.is_soundscape() {
            if let Some(sink) = self.player.play_bed(sound, self.options.gain(bus)) {
                self.preview = Some((
                    bus,
                    now + Duration::from_secs(if choice.is_some() { 10 } else { 120 }),
                ));
                self.preview_work = choice;
                self.player.preview = Some((bus, sink));
                return true;
            }
            return false;
        }
        let (clip, gain) = match bus {
            SoundBus::Work => (clips::hum(true), 0.11),
            SoundBus::Voice => (Line::Turn.clip(false, None), 0.55),
        };
        if let Some((duration, sink)) =
            self.player
                .play(clip.bytes, clip.label, self.options.gain(bus), gain, 1.)
        {
            self.preview = Some((bus, now + duration));
            self.preview_work = choice;
            self.player.preview = sink.map(|sink| (bus, sink));
            true
        } else {
            false
        }
    }

    pub fn stop_preview(&mut self) {
        self.preview = None;
        self.preview_work = None;
        self.player.preview = None;
    }

    fn clear_recap(&mut self) -> Option<ReplyRecap> {
        if self.player.recap.take().is_some() {
            self.player.until = None;
        }
        self.recap.take()
    }

    fn play_recap(&mut self, clip: Arc<[u8]>) -> bool {
        let Some(recap) = self.recap.as_mut() else { return false };
        let Some((duration, sink)) = self.player.play(clip.clone(), "reply-recap", self.options.recap_gain(), 1., 1.)
        else { return false };
        self.player.hum = None;
        self.player.recap = sink;
        recap.phase = RecapPhase::Ready { clip, end: Some(Instant::now() + duration) };
        true
    }

    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut recap_due = None;
        match self.recap.as_mut().map(|recap| &mut recap.phase) {
            Some(RecapPhase::Requested(deadline)) if *deadline <= now => {
                self.clear_recap();
            }
            Some(RecapPhase::Requested(deadline)) => recap_due = Some(*deadline),
            Some(phase @ RecapPhase::CapturePreparing(_))
                if matches!(&*phase, RecapPhase::CapturePreparing(ready) if *ready <= now) =>
            {
                let end = now + CAPTURE_RECAP_LENGTH;
                *phase = RecapPhase::Ready { clip: Arc::from([]), end: Some(end) };
                recap_due = Some(end);
            }
            Some(RecapPhase::CapturePreparing(ready)) => recap_due = Some(*ready),
            Some(RecapPhase::Ready { end, .. }) if end.is_some_and(|until| until <= now) => {
                if self.player.recap.as_ref().is_none_or(Sink::empty) {
                    self.player.recap = None;
                    *end = None;
                } else {
                    recap_due = Some(now + Duration::from_millis(100));
                }
            }
            Some(RecapPhase::Ready { end, .. }) => recap_due = *end,
            _ => {}
        }
        let recap_playing = matches!(
            self.recap.as_ref().map(|recap| &recap.phase),
            Some(RecapPhase::Ready { end: Some(_), .. }),
        );
        if self.preview.is_some_and(|(_, end)| end <= now) {
            self.stop_preview();
            self.call_preview = None;
        }
        if self.gather_due.is_some_and(|at| at <= now) {
            self.say_finishes(now);
        }
        let mut next_name = None;
        if let Some(spoken) = &self.spoken {
            if now >= spoken.expires {
                self.spoken = None;
            } else if now < spoken.at {
                next_name = Some(spoken.at);
            } else if self.player.voice.as_ref().is_some_and(|sink| !sink.empty()) {
                next_name = Some((now + Duration::from_millis(50)).min(spoken.expires));
            } else if let Some((_, bytes)) =
                self.names.iter().find(|(name, _)| *name == spoken.name)
            {
                if let Some((duration, sink)) = self.player.play(
                    bytes.clone(),
                    "spoken-name",
                    self.options.gain(SoundBus::Voice),
                    0.55,
                    1.,
                ) {
                    self.speaking_until = Some(now + duration + Duration::from_millis(600));
                    self.player.name = sink;
                }
                self.spoken = None;
            } else {
                next_name = Some(spoken.expires);
            }
        }
        if self.next_hum.is_some_and(|at| at <= now) {
            self.next_hum = Some(now + HUM_EVERY);
            if self.preview.is_none()
                && !recap_playing
                && self.speaking_until.is_none_or(|until| until <= now)
                && self.player.voice.as_ref().is_none_or(Sink::empty)
                && self.player.name.as_ref().is_none_or(Sink::empty)
            {
                let work = self.options.work;
                let gain = self.options.gain(SoundBus::Work);
                if work == WorkSound::Classic {
                    let clip = clips::hum(false);
                    let speed = if self.low_hum { 98. / 110. } else { 1. };
                    if let Some((_, sink)) =
                        self.player.play(clip.bytes, clip.label, gain, 0.11, speed)
                    {
                        self.player.hum = sink;
                        self.low_hum = !self.low_hum;
                    }
                } else {
                    let sound = if work == WorkSound::Random {
                        use rand::seq::IteratorRandom as _;
                        WorkSound::SOUNDSCAPES
                            .into_iter()
                            .filter(|sound| Some(*sound) != self.last_bed)
                            .choose(&mut rand::rng())
                            .unwrap_or(WorkSound::PadDrift)
                    } else {
                        work
                    };
                    self.player.bed = self.player.play_bed(sound, gain);
                    if self.player.bed.is_some() {
                        self.last_bed = Some(sound);
                        self.next_hum = None;
                    }
                }
            }
        }
        if let Some(bed) = &self.player.bed {
            let level = if self.preview.is_some() {
                0.
            } else if recap_playing || self.speaking_until.is_some_and(|until| until > now) {
                0.2
            } else {
                1.
            };
            bed.set_volume(self.options.gain(SoundBus::Work) * level);
        }
        [
            recap_due,
            self.next_hum,
            self.gather_due,
            next_name,
            self.preview.map(|(_, end)| end),
            self.player
                .bed
                .as_ref()
                .and(self.speaking_until.filter(|until| *until > now)),
            self.player.release(now),
        ]
        .into_iter()
        .flatten()
        .min()
    }
}

thread_local! {
    // The media review player's own stream: alive while any review sink holds it, reopened on the next play.
    static REVIEW_STREAM: std::cell::RefCell<std::sync::Weak<OutputStream>> = std::cell::RefCell::new(std::sync::Weak::new());
}

impl Desktop {
    pub(crate) fn review_audio_sink(&mut self) -> Option<(Sink, Arc<OutputStream>)> {
        let stream = REVIEW_STREAM.with(|slot| {
            if let Some(stream) = slot.borrow().upgrade() {
                return Some(stream);
            }
            let mut stream = OutputStreamBuilder::open_default_stream().ok()?;
            stream.log_on_drop(false);
            let stream = Arc::new(stream);
            *slot.borrow_mut() = Arc::downgrade(&stream);
            Some(stream)
        })?;
        Some((Sink::connect_new(stream.mixer()), stream))
    }

    pub(crate) fn reply_listen(&self, session: &str, reply: &str) -> ReplyListen {
        let Some(recap) = self.audio.recap.as_ref()
            .filter(|recap| recap.session == session && recap.reply == reply)
        else { return ReplyListen::Listen };
        match recap.phase {
            RecapPhase::Ready { end: Some(_), .. } => ReplyListen::Stop,
            RecapPhase::Ready { end: None, .. } => ReplyListen::Replay,
            _ => ReplyListen::Preparing,
        }
    }

    pub(crate) fn toggle_reply_recap(
        &mut self,
        session: String,
        reply: String,
        prompt: String,
        text: String,
        cx: &mut Context<Self>,
    ) {
        if !self.is_selected(&session) || self.lite_mode() || !self.store.voice_on || text.is_empty()
        {
            return;
        }
        if self.capture_has_session() {
            let now = Instant::now();
            match self.reply_listen(&session, &reply) {
                ReplyListen::Stop => { self.audio.clear_recap(); }
                ReplyListen::Preparing => return,
                ReplyListen::Replay => {
                    if let Some(ReplyRecap { phase: RecapPhase::Ready { end, .. }, .. }) =
                        self.audio.recap.as_mut()
                    {
                        *end = Some(now + CAPTURE_RECAP_LENGTH);
                    }
                }
                ReplyListen::Listen => {
                    self.audio.recap = Some(ReplyRecap {
                        session, reply, source: text, id: None,
                        phase: RecapPhase::CapturePreparing(now + Duration::from_millis(1100)),
                    });
                }
            }
            self.sync_audio(cx);
            cx.notify();
            return;
        }
        if !self.can_write() {
            return;
        }
        match self.reply_listen(&session, &reply) {
            ReplyListen::Stop => { self.audio.clear_recap(); }
            ReplyListen::Preparing => return,
            state => {
                if !self.request(ClientMessage::Seen) {
                    return;
                }
                let cached = self.audio.recap.as_ref().and_then(|recap| match &recap.phase {
                    RecapPhase::Ready { clip, .. }
                        if state == ReplyListen::Replay && recap.source == text => Some(clip.clone()),
                    _ => None,
                });
                if let Some(clip) = cached {
                    if !self.audio.play_recap(clip) {
                        self.fail_reply_recap();
                    }
                } else {
                    if let Some(previous) = self.audio.clear_recap()
                        && matches!(previous.phase, RecapPhase::Preparing)
                        && let Some(id) = previous.id
                    {
                        self.request(ClientMessage::VoiceCancel {
                            session_id: previous.session, id, kind: ClientMessageVoiceCancelKind::Recap,
                        });
                    }
                    if self.request(ClientMessage::VoiceRecap {
                        session_id: session.clone(), reply: reply.clone(), prompt, text: text.clone(),
                    }) {
                        self.audio.recap = Some(ReplyRecap {
                            session, reply, source: text, id: None,
                            phase: RecapPhase::Requested(Instant::now() + RECAP_ACK_WAIT),
                        });
                    }
                }
            }
        }
        self.sync_audio(cx);
        cx.notify();
    }

    fn fail_reply_recap(&mut self) {
        self.audio.clear_recap();
        self.store.notice = Some(tr("The voice recap failed.").into());
    }

    pub(crate) fn call_preview_available(&self) -> bool {
        self.audio.call_preview_usable && !self.lite_mode() && self.can_write()
    }

    pub(crate) fn previewing_call_voice(&self, voice: Option<&str>) -> bool {
        self.audio.call_preview.as_ref().is_some_and(|(_, current)| current.as_deref() == voice)
    }

    pub(crate) fn cancel_call_voice_preview(&mut self, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.audio.call_preview.take() {
            self.request(ClientMessage::VoicePreviewCancel { id });
            self.stop_sound_preview(cx);
        }
    }

    pub(crate) fn preview_call_voice(&mut self, voice: Option<String>, cx: &mut Context<Self>) {
        let active = self.previewing_call_voice(voice.as_deref());
        self.cancel_call_voice_preview(cx);
        if !active && self.call_preview_available() {
            let id = format!("gpui-{:016x}", rand::random::<u64>());
            if self.request(ClientMessage::VoicePreview { id: id.clone(), voice: voice.clone() }) {
                self.audio.call_preview = Some((id, voice));
                cx.notify();
            }
        }
    }

    fn audio_options(&self) -> Options {
        let prefs = &self.panel_ui.preferences;
        Options {
            work: prefs.work_sound(),
            voice: prefs.sound_voice,
            effects: prefs.sound_effects,
            work_volume: prefs.sound_work_volume.unwrap_or(60),
            voice_volume: prefs.sound_voice_volume.unwrap_or(60),
        }
    }

    pub(crate) fn claim_audio_speaker(&mut self) {
        let options = self.audio_options();
        if self.store.connected()
            && self.stress.is_none()
            && !self.lite_mode()
            && std::env::var_os("SHOT_SESSION").is_none()
            && (options.work != WorkSound::Off || options.voice || options.effects)
        {
            self.request(ClientMessage::Seen);
        }
    }

    pub(crate) fn sound_preferences_changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        if window.is_window_active() && !self.audio.speaker {
            self.claim_audio_speaker();
        }
        self.sync_audio(cx);
        cx.notify();
    }

    pub(crate) fn previewing_sound(&self, bus: SoundBus, choice: Option<WorkSound>) -> bool {
        self.audio
            .preview
            .is_some_and(|(playing, _)| playing == bus)
            && self.audio.preview_work == choice
    }

    pub(crate) fn stop_sound_preview(&mut self, cx: &mut Context<Self>) {
        self.audio.stop_preview();
        self.sync_audio(cx);
        cx.notify();
    }

    pub(crate) fn preview_sound(
        &mut self,
        bus: SoundBus,
        choice: Option<WorkSound>,
        cx: &mut Context<Self>,
    ) {
        if !self.offline_replay && self.stress.is_none() && self.window_visible && !self.lite_mode() {
            self.audio
                .configure(self.audio_options(), true, Instant::now());
            if !self.audio.toggle_preview(bus, choice, Instant::now()) {
                self.store.notice = Some(tr("The audio preview could not play.").into());
            }
            self.sync_audio(cx);
            cx.notify();
        }
    }

    pub(super) fn sync_audio(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let options = self.audio_options();
        let active = self.window_visible && self.stress.is_none() && !self.lite_mode();
        if self.audio.recap.as_ref().is_some_and(|recap| {
            !active || !self.store.voice_on || !self.is_selected(&recap.session)
        }) {
            self.audio.clear_recap();
        }
        self.audio.configure(options, active && !self.offline_replay, now);
        for name in std::mem::take(&mut self.audio.requests) {
            if !self.request(ClientMessage::VoiceLine {
                text: name.text.clone(),
                glitch: name.glitch,
            }) {
                self.audio.name_ready(name, None);
            }
        }
        let due = self.audio.tick(now);
        if due != self.audio_due {
            self.audio_due = due;
            self.audio_timer = due.map(|due| {
                let timer = cx
                    .background_executor()
                    .timer(due.saturating_duration_since(now));
                cx.spawn(async move |weak, cx| {
                    timer.await;
                    let _ = weak.update(cx, |app, cx| {
                        app.audio_due = None;
                        app.sync_audio(cx);
                        cx.notify();
                    });
                })
            });
        }
    }

    pub(super) fn observe_audio(
        &mut self,
        message: &ServerMessage,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let now = Instant::now();
        match message {
            ServerMessage::Voice { session_id, id, reply, state, url, .. }
                if let Some(recap) = self.audio.recap.as_mut()
                    && recap.session == *session_id && recap.reply == *reply =>
            {
                let asked = matches!(recap.phase, RecapPhase::Requested(_));
                let same = recap.id.as_ref() == Some(id);
                match state {
                    VoiceState::Dropped if same => { self.audio.clear_recap(); }
                    VoiceState::Preparing if asked && self.audio.speaker => {
                        recap.id = Some(id.clone());
                        recap.phase = RecapPhase::Preparing;
                    }
                    VoiceState::Ready
                        if self.audio.speaker && (asked || same && matches!(recap.phase, RecapPhase::Preparing)) =>
                    {
                        if let (ConnectionState::Connected { web_port, .. }, Some(path)) =
                            (self.store.connection, url.clone())
                        {
                            recap.id = Some(id.clone());
                            recap.phase = RecapPhase::Downloading;
                            let id = id.clone();
                            let fetch = cx.background_executor().spawn(async move {
                                read_reply_recap(web_port, &path)
                            });
                            cx.spawn(async move |weak, cx| {
                                let bytes = fetch.await;
                                let _ = weak.update(cx, |app, cx| {
                                    app.sync_audio(cx);
                                    if !app.audio.recap.as_ref().is_some_and(|recap| {
                                        recap.id.as_ref() == Some(&id) && matches!(recap.phase, RecapPhase::Downloading)
                                    }) {
                                        return;
                                    }
                                    if !bytes.is_some_and(|bytes| app.audio.play_recap(bytes.into())) {
                                        app.fail_reply_recap();
                                    }
                                    app.sync_audio(cx);
                                    cx.notify();
                                });
                            }).detach();
                        } else {
                            self.fail_reply_recap();
                        }
                    }
                    _ => return,
                }
            }
            ServerMessage::VoicePreviewStatus { usable } => {
                self.audio.call_preview_usable = *usable;
                if !usable { self.cancel_call_voice_preview(cx); }
            }
            ServerMessage::VoicePreview { id, state, url, error }
                if self.audio.call_preview.as_ref().is_some_and(|(current, _)| current == id) =>
            {
                use crate::protocol::ServerMessageVoicePreviewState as State;
                match state {
                    State::Failed => {
                        self.audio.call_preview = None;
                        self.store.notice = Some(error.as_deref().unwrap_or(tr("The voice preview failed")).to_owned().into());
                    }
                    State::Ready => {
                        let (ConnectionState::Connected { web_port, .. }, Some(path)) =
                            (self.store.connection, url.clone()) else { return; };
                        let id = id.clone();
                        let fetch = cx.background_executor().spawn(async move {
                            crate::server::read_voice_clip(web_port, &path)
                        });
                        cx.spawn(async move |weak, cx| {
                            let bytes = fetch.await;
                            let _ = weak.update(cx, |app, cx| {
                                if !app.call_preview_available() || app.audio.call_preview.as_ref().is_none_or(|(current, _)| current != &id) {
                                    return;
                                }
                                let playback = bytes.and_then(|bytes| app.audio.player.play(bytes, "call-voice-preview", 1., 1., 1.));
                                if let Some((duration, sink)) = playback {
                                    app.audio.preview = Some((SoundBus::Voice, Instant::now() + duration));
                                    app.audio.player.preview = sink.map(|sink| (SoundBus::Voice, sink));
                                } else {
                                    app.audio.call_preview = None;
                                    app.store.notice = Some(tr("The voice preview could not play").into());
                                }
                                app.sync_audio(cx);
                                cx.notify();
                            });
                        }).detach();
                    }
                    _ => {}
                }
            }
            ServerMessage::Speaker { on } => {
                self.audio.speaker = *on;
                if !on && self.audio.recap.as_ref().is_some_and(|recap| {
                    matches!(recap.phase, RecapPhase::Preparing | RecapPhase::Downloading)
                }) {
                    self.audio.clear_recap();
                }
            }
            ServerMessage::VoiceOn { on, kokoro, .. } => {
                self.audio.kokoro = kokoro.unwrap_or(false);
                if !on.unwrap_or(false) {
                    self.audio.clear_recap();
                }
            }
            ServerMessage::Sessions { open, .. } => {
                self.audio.roster(
                    &self.store.roster,
                    open,
                    self.store.current.as_deref(),
                    self.window_visible && window.is_window_active(),
                    now,
                );
            }
            ServerMessage::Panel {
                session_id,
                agents,
                procs,
                ..
            } if self.is_selected(session_id) => {
                if let Some(before) = self.store.panels.get(session_id) {
                    self.audio.panel(before, agents, procs, now);
                }
            }
            ServerMessage::Terminal { sessions } => {
                self.audio.terminal(&self.store.terminal, sessions, now)
            }
            ServerMessage::Event(event)
                if self.is_selected(&event.session_id)
                    && event.seq > self.store.active.last_seq =>
            {
                let kind = match &event.body {
                    ServerEvent::Error { .. } => Some(Urgent::Error),
                    ServerEvent::Permission { id, questions, .. }
                        if !self.store.active.pending_asks.contains_key(id) =>
                    {
                        Some(
                            if questions
                                .as_ref()
                                .is_some_and(|questions| !questions.is_empty())
                            {
                                Urgent::Question
                            } else {
                                Urgent::Permission
                            },
                        )
                    }
                    ServerEvent::Tool {
                        id,
                        detail:
                            Some(
                                ToolDetail::Choice { .. }
                                | ToolDetail::Round { .. }
                                | ToolDetail::Prototype { .. }
                                | ToolDetail::Checklist { .. }
                                | ToolDetail::VisualMode { .. },
                            ),
                        partial: None | Some(false),
                        ..
                    } if !self.store.active.pending_asks.contains_key(id) => Some(Urgent::Question),
                    _ => None,
                };
                if let Some(kind) = kind {
                    self.audio.urgent(kind, "", now);
                }
            }
            ServerMessage::VoiceLine { text, glitch, url } => {
                let name = Name {
                    text: text.clone(),
                    glitch: *glitch,
                };
                if !self.audio.expects_name(&name) {
                    return;
                }
                if let (ConnectionState::Connected { web_port, .. }, Some(path)) =
                    (self.store.connection, url.clone())
                {
                    let fetch = cx
                        .background_executor()
                        .spawn(async move { crate::server::read_voice_clip(web_port, &path) });
                    cx.spawn(async move |weak, cx| {
                        let bytes = fetch.await;
                        let _ = weak.update(cx, |app, cx| {
                            app.audio.name_ready(name, bytes);
                            app.sync_audio(cx);
                        });
                    })
                    .detach();
                } else {
                    self.audio.name_ready(name, None);
                }
            }
            _ => return,
        }
        self.sync_audio(cx);
    }
}
