use crate::i18n::{pt_br, tr, trf};
use crate::protocol::{
    Attachment, ChangeFile, RelayFrom, RelayedEvent, ServerEvent, SessionOrigin, Status, TextLink,
    ToolDetail, WakeVia,
};
use gpui::SharedString;
use crate::protocol::pairing::{PairDraft, PairResult};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    User,
    Assistant,
    Tool,
    Permission,
    Error,
    Change,
    Notice,
    PairDraft,
    PairResult,
}

pub struct Permission {
    pub tool: SharedString,
    pub prompt: SharedString,
    pub simple: bool,
    pub outcome: Option<&'static str>,
    pub(super) request: Option<Box<ServerEvent>>,
    pub(super) resolved: Option<Box<ServerEvent>>,
}

#[derive(Default)]
pub(super) struct UserDetails {
    pub(super) files: Vec<Attachment>,
    pub(super) pastes: Vec<String>,
    pub(super) links: Vec<TextLink>,
    pub(super) origin: Option<SessionOrigin>,
    pub(super) phone: bool,
    pub(super) paired: bool,
    pub(super) state: Option<&'static str>,
    pub(super) retryable: bool,
}

pub(super) struct Change {
    pub(super) id: SharedString,
    pub(super) name: SharedString,
    pub(super) owner: String,
    pub(super) kind: Option<crate::protocol::ServerEventChangesKind>,
    pub(super) add: f64,
    pub(super) rm: f64,
    pub(super) more: f64,
    pub(super) files: Vec<ChangeFile>,
}

pub(super) struct Relay {
    pub(super) from: RelayFrom,
    pub(super) original: String,
    pub(super) gone: bool,
}

pub(super) enum Activity {
    Thought {
        id: SharedString,
        text: String,
        since: Option<f64>,
        end: Option<f64>,
    },
    Tool(Box<Tool>),
}

pub(super) struct Tool {
    pub(super) id: SharedString,
    pub(super) name: SharedString,
    pub(super) verb: SharedString,
    pub(super) summary: SharedString,
    pub(super) desc: Option<SharedString>,
    pub(super) detail: Option<ToolDetail>,
    pub(super) partial: bool,
    pub(super) result: Option<Box<ServerEvent>>,
    pub(super) note: Option<SharedString>,
    pub(super) parent: Option<SharedString>,
    pub(super) replaced: bool,
    // A later call or reply of the same turn shows this file again, so this one folds to a line (fold_shown).
    pub(super) dup: bool,
}

impl Activity {
    fn id(&self) -> &SharedString {
        match self {
            Self::Thought { id, .. } => id,
            Self::Tool(tool) => &tool.id,
        }
    }
}

pub struct Row {
    pub id: SharedString,
    pub kind: Kind,
    pub text: String,
    pub summary: SharedString,
    pub tool_status: Option<&'static str>,
    pub permission: Option<Permission>,
    pub(crate) first_seq: Option<i64>,
    pub(super) user: Option<Box<UserDetails>>,
    pub(super) pair_draft: Option<Box<PairDraft>>,
    pub(super) pair_result: Option<Box<PairResult>>,
    pub(super) activities: Vec<Activity>,
    pub(super) changes: Vec<Change>,
    pub(super) advisor: Option<Box<ServerEvent>>,
    pub(super) relay: Option<Relay>,
    pub(super) tldr: Option<(SharedString, f64)>,
    pub(super) receipt: Option<std::rc::Rc<crate::protocol::TurnReceipt>>,
    pub(super) at: Option<f64>,
    pub(super) wake: bool,
    pub(super) wake_subject: Option<std::ops::Range<usize>>,
    pub(super) open: HashSet<SharedString>,
    pub(super) activity_changed_at: Option<std::time::Instant>,
    pub(super) delivered_at: Option<std::time::Instant>,
    pub(super) stretch_opened: Option<(usize, std::time::Instant)>,
    // A proc-exit row's background task, whose log "View log" opens.
    pub(super) proc_task: Option<String>,
}

#[derive(Default)]
pub struct Transcript {
    pub rows: Vec<Row>,
    index: HashMap<(Kind, SharedString), usize>,
    group: Option<usize>,
    // Results can arrive on a newer page than their tool or permission.
    deferred: VecDeque<ServerEvent>,
    pub status: Status,
    pub live: Option<usize>,
    pub announcement: Option<SharedString>,
    // The session's folders, for matching the relative paths of tool rows to absolute ones.
    pub(crate) root: super::shown::PathRoot,
    // Calls fold_shown folded since the last frame; the view remeasures their rows.
    pub(crate) refolded: std::cell::Cell<Vec<SharedString>>,
}

impl Row {
    pub(crate) fn permission_title(&self) -> String {
        match self.permission.as_ref().and_then(|permission| permission.request.as_deref()) {
            Some(ServerEvent::Permission { tool, title: None, .. }) => trf("Allow {tool}?", &[("tool", tool)]),
            _ => self.text.clone(),
        }
    }

    pub(super) fn display_notice(&self) -> (String, Option<std::ops::Range<usize>>) {
        if !pt_br() {
            return (self.text.clone(), self.wake_subject.clone());
        }
        if self.summary == "quiet" {
            return (tr("Agent reports arrived, but Main did not reply").into(), None);
        }
        if self.wake && self.wake_subject.is_none() {
            return (tr("Update · continued on its own").into(), None);
        }
        let Some(subject) = self.wake_subject.clone() else {
            return (self.text.clone(), None);
        };
        let before = &self.text[..subject.start];
        let name = &self.text[subject.clone()];
        let after = &self.text[subject.end..];
        let (key, suffix) = match before {
            "Background agent " => ("Background agent {name} finished", " finished"),
            "Background command " => ("Background command {name} finished", " finished"),
            "Monitor event " => ("Monitor event {name}", ""),
            _ => ("Update · {name}", ""),
        };
        let (prefix, tail) = tr(key).split_once("{name}").unwrap_or(("", ""));
        let mut text = format!("{prefix}{name}{tail}");
        if let Some(count) = after.strip_prefix(suffix).and_then(|s| s.strip_prefix(" +"))
            .and_then(|s| s.strip_suffix(" more"))
        {
            text.push_str(&trf(" +{n} more", &[("n", &count)]));
        }
        (text, Some(prefix.len()..prefix.len() + name.len()))
    }

    pub(crate) fn outgoing(message: &crate::protocol::ClientMessage) -> Self {
        let crate::protocol::ClientMessage::Send { id: Some(id), text, files, thumbs, pastes, links, .. } = message else {
            unreachable!("outbox stores identified sends");
        };
        let mut row = Self::new(Kind::User, id.clone().into());
        row.text.clone_from(text);
        row.user = Some(Box::new(UserDetails {
            files: files.iter().flatten().enumerate().map(|(index, file)| Attachment {
                name: file.name.clone(),
                kind: file.kind.clone(),
                thumb: thumbs.as_ref().and_then(|thumbs| thumbs.get(index)).cloned().flatten(),
                src: None,
            }).collect(),
            pastes: pastes.clone().unwrap_or_default(),
            links: links.clone().unwrap_or_default(),
            ..Default::default()
        }));
        row
    }

    fn new(kind: Kind, id: SharedString) -> Self {
        Self {
            id,
            kind,
            text: String::new(),
            summary: "".into(),
            tool_status: None,
            permission: None,
            first_seq: None,
            user: None,
            pair_draft: None,
            pair_result: None,
            activities: Vec::new(),
            changes: Vec::new(),
            advisor: None,
            relay: None,
            tldr: None,
            receipt: None,
            at: None,
            wake: false,
            wake_subject: None,
            open: HashSet::new(),
            activity_changed_at: None,
            delivered_at: None,
            stretch_opened: None,
            proc_task: None,
        }
    }

    fn plain_tool_group(&self) -> bool {
        self.kind == Kind::Tool && self.activities.iter().all(|item| match item {
            Activity::Thought { .. } => true,
            Activity::Tool(tool) => tool.detail.as_ref().is_none_or(|detail| {
                matches!(detail, ToolDetail::Diff { .. })
            }),
        })
    }

    pub(super) fn removed_from_queue(&self) -> bool {
        self.user.as_ref().is_some_and(|user| user.state == Some("Removed from queue"))
    }
}

impl Transcript {
    pub fn apply(&mut self, event: &ServerEvent) -> Option<usize> {
        self.apply_at(event, None)
    }

    pub fn apply_at(&mut self, event: &ServerEvent, at: Option<f64>) -> Option<usize> {
        match event {
            ServerEvent::User {
                id,
                text,
                files,
                pastes,
                links,
                phone,
                paired,
                origin,
                queued,
                stopped,
                ..
            } => {
                let queued = queued.unwrap_or_default();
                if !queued {
                    self.break_group();
                } else {
                    self.group = None;
                }
                let (index, row) = self.put(Kind::User, id.clone().into());
                row.text.clone_from(text);
                row.at = at;
                row.user = Some(Box::new(UserDetails {
                    files: files.clone().unwrap_or_default(),
                    pastes: pastes.clone().unwrap_or_default(),
                    links: links.clone().unwrap_or_default(),
                    phone: phone.unwrap_or_default(),
                    paired: paired.is_some(),
                    origin: origin.clone(),
                    state: if queued {
                        Some("Queued")
                    } else if stopped.unwrap_or_default() {
                        Some("Stopped before a reply")
                    } else {
                        None
                    },
                    ..Default::default()
                }));
                Some(index)
            }
            ServerEvent::PairDraft(draft) => {
                let (index, row) = self.put(Kind::PairDraft, draft.id.clone().into());
                row.at = row.at.or(at);
                row.text.clone_from(&draft.text);
                row.pair_draft = Some(Box::new(draft.clone()));
                Some(index)
            }
            ServerEvent::PairResult(result) => {
                let (index, row) = self.put(Kind::PairResult, format!("pair:{}", result.id).into());
                row.at = row.at.or(at);
                row.text.clone_from(&result.text);
                row.pair_result = Some(Box::new(result.clone()));
                Some(index)
            }
            ServerEvent::Text { id, delta } => {
                self.group = None;
                let (index, row) = self.put(Kind::Assistant, id.clone().into());
                // Only the line the chunk lands on and the chunk itself are checked for an image line.
                let line = row.text.rfind('\n').map_or(0, |at| at + 1);
                row.text.push_str(delta);
                row.at = row.at.or(at);
                let shows = super::shown::has_image_line(&row.text[line..]);
                self.live = Some(index);
                if shows {
                    self.fold_shown(index);
                }
                Some(index)
            }
            ServerEvent::Thinking { id, .. } | ServerEvent::ThinkingDelta { id, .. } => {
                let id = SharedString::from(id.clone());
                self.live = None;
                if matches!(event, ServerEvent::Thinking { text, .. } if text.trim().is_empty()) {
                    let index = self.lookup(Kind::Tool, &id)?;
                    if self.rows[index].id != id {
                        self.index.remove(&(Kind::Tool, id.clone()));
                    }
                    self.rows[index].activities.retain(|item| item.id() != &id);
                    return Some(index);
                }
                let index = self.activity_group(&id, None);
                let activities = &mut self.rows[index].activities;
                let thought = match event {
                    ServerEvent::Thinking {
                        text, since, end, ..
                    } => Activity::Thought {
                        id: id.clone(),
                        text: text.clone(),
                        since: *since,
                        end: *end,
                    },
                    ServerEvent::ThinkingDelta { delta, since, .. } => {
                        if let Some(Activity::Thought { text, .. }) =
                            activities.iter_mut().find(|item| item.id() == &id)
                        {
                            text.push_str(delta);
                            return Some(index);
                        }
                        Activity::Thought {
                            id: id.clone(),
                            text: delta.clone(),
                            since: Some(*since),
                            end: None,
                        }
                    }
                    _ => unreachable!(),
                };
                if let Some(old) = activities.iter_mut().find(|item| item.id() == &id) {
                    *old = thought;
                } else {
                    activities.push(thought);
                }
                Some(index)
            }
            ServerEvent::Tool {
                id,
                name,
                verb,
                summary,
                desc,
                detail,
                replaces,
                parent,
                fold,
                partial,
                ..
            } => {
                if let Some(fold) = fold {
                    return self.lookup(Kind::Tool, fold);
                }
                let id = SharedString::from(id.clone());
                let rich = detail
                    .as_ref()
                    .is_some_and(|detail| !matches!(detail, ToolDetail::Diff { .. }));
                if !rich && parent.is_none() && self.lookup(Kind::Permission, &id).is_some() {
                    return None;
                }
                let old_index = replaces
                    .as_deref()
                    .and_then(|old| self.lookup(Kind::Tool, old));
                let index = if rich {
                    self.break_group();
                    self.put(Kind::Tool, id.clone()).0
                } else {
                    self.activity_group(&id, parent.as_deref())
                };
                if let (Some(replaces), Some(old_index)) = (replaces, old_index)
                    && let Some(old) = self.tool_mut(old_index, replaces)
                {
                    old.replaced = true;
                } else if replaces.is_some() {
                    self.defer_update(event);
                }
                let tool = Tool {
                    id: id.clone(),
                    name: name.clone().into(),
                    verb: verb.clone().into(),
                    summary: summary.clone().into(),
                    desc: desc.clone().map(Into::into),
                    detail: detail.clone(),
                    partial: partial.unwrap_or_default(),
                    result: None,
                    note: None,
                    parent: parent.clone().map(Into::into),
                    replaced: false,
                    dup: false,
                };
                let row = &mut self.rows[index];
                row.at = row.at.or(at);
                row.summary = tool.summary.clone();
                if let Some(old) = self.tool_mut(index, &id) {
                    let result = old.result.take();
                    let note = old.note.take();
                    *old = Tool {
                        result,
                        note,
                        dup: old.dup,
                        ..tool
                    };
                } else {
                    self.rows[index]
                        .activities
                        .push(Activity::Tool(Box::new(tool)));
                }
                if matches!(detail, Some(ToolDetail::Review { .. })) && !partial.unwrap_or_default() {
                    self.fold_shown(index);
                }
                Some(old_index.unwrap_or(index))
            }
            ServerEvent::ToolResult { .. }
            | ServerEvent::ToolNote { .. }
            | ServerEvent::Tldr { .. }
            | ServerEvent::Receipt { .. }
            | ServerEvent::Delivered { .. }
            | ServerEvent::Unqueued { .. }
            | ServerEvent::PermissionResolved { .. } => {
                let changed = self.update_row(event);
                if changed.is_none() {
                    self.defer_update(event);
                }
                if let (Some(index), ServerEvent::ToolResult { id, error: None, images: Some(images), .. }) = (changed, event)
                    && !images.is_empty()
                    && self.rows[index].activities.iter().any(|item| {
                        matches!(item, Activity::Tool(tool) if tool.id == id.as_str() && matches!(tool.detail, Some(ToolDetail::Picture { .. })))
                    })
                {
                    self.fold_shown(index);
                }
                changed
            }
            ServerEvent::Permission {
                id,
                tool,
                summary,
                command,
                title,
                plan,
                questions,
                ..
            } => {
                let group = self.lookup(Kind::Tool, id).filter(|&index| {
                    self.rows[index].activities.iter().any(|item| {
                        matches!(item, Activity::Tool(tool) if tool.id == id.as_str()
                            && tool.parent.is_none()
                            && tool.detail.as_ref().is_none_or(|detail| matches!(detail, ToolDetail::Diff { .. })))
                    })
                });
                self.break_group();
                let (index, row) = self.put(Kind::Permission, id.clone().into());
                row.text = title.clone().unwrap_or_else(|| format!("Allow {tool}?"));
                let simple = plan.is_none() && questions.is_none();
                row.permission = Some(Permission {
                    tool: tool.clone().into(),
                    prompt: command
                        .as_ref()
                        .or(plan.as_ref())
                        .unwrap_or(summary)
                        .clone()
                        .into(),
                    simple,
                    outcome: None,
                    request: Some(Box::new(event.clone())),
                    resolved: None,
                });
                Some(group.unwrap_or(index))
            }
            ServerEvent::Changes {
                id,
                turn,
                owner,
                kind,
                name,
                main,
                files,
                add,
                rm,
                more,
                ..
            } => {
                if self.lookup(Kind::Change, turn).is_none() {
                    if files.is_empty() {
                        return None;
                    }
                }
                let (index, row) = self.put(Kind::Change, turn.clone().into());
                let change = Change {
                    id: id.clone().into(),
                    owner: owner.clone(),
                    kind: kind.clone(),
                    name: if *main {
                        "Main".into()
                    } else {
                        name.clone().into()
                    },
                    add: *add,
                    rm: *rm,
                    more: *more,
                    files: files.clone(),
                };
                if let Some(old) = row.changes.iter_mut().find(|old| old.id == change.id) {
                    *old = change;
                } else {
                    row.changes.push(change);
                }
                Some(index)
            }
            ServerEvent::Wake { id, from } => {
                let (label, subject) = match from.first() {
                    Some(wake) => match wake.via {
                        Some(WakeVia::Agent) => ("Background agent ", " finished"),
                        Some(WakeVia::Command) => ("Background command ", " finished"),
                        Some(WakeVia::Monitor) => ("Monitor event ", ""),
                        _ => ("Update · ", ""),
                    },
                    None => ("Update · ", ""),
                };
                let name = from
                    .first()
                    .map_or("continued on its own", |wake| wake.name.as_str());
                let range = label.len()..label.len() + name.len();
                let mut label = format!("{label}{name}{subject}");
                if from.len() > 1 {
                    label.push_str(&format!(" +{} more", from.len() - 1));
                }
                self.break_group();
                let (index, row) = self.put_row(Kind::Notice, id.clone().into(), true);
                row.text = label;
                row.at = at;
                row.wake = true;
                row.wake_subject = from.first().map(|_| range);
                Some(index)
            }
            ServerEvent::Quiet { id, .. } => {
                let index = self.notice(
                    id,
                    "Agent reports arrived, but Main did not reply".into(),
                    at,
                )?;
                self.rows[index].summary = "quiet".into();
                Some(index)
            }
            ServerEvent::ProviderSwitch { id, from, to } => {
                let index = self.notice(id, format!("{} → {}", from.model, to.model), at)?;
                self.rows[index].summary = "provider-switch".into();
                Some(index)
            }
            // Its time arrives as the SeqEvent's `at`.
            ServerEvent::LinkMark { id, text } => {
                let index = self.notice(id, text.clone(), at)?;
                self.rows[index].summary = "link-mark".into();
                Some(index)
            }
            ServerEvent::ProcExit { id, name, code, ms, task_id } => {
                // A fixed duration, so no ticking run_for here.
                let seconds = (ms / 1000.).floor() as i64;
                let time = if seconds < 60 { crate::i18n::trf("{n} s", &[("n", &seconds)]) } else { crate::i18n::trf("{n} min", &[("n", &(seconds / 60))]) };
                let text = crate::i18n::trf("{name} exited with code {code} after {time}", &[
                    ("name", name), ("code", &(*code as i64)), ("time", &time),
                ]);
                let index = self.notice(id, text, at)?;
                self.rows[index].summary = "proc-exit".into();
                self.rows[index].proc_task = task_id.clone();
                Some(index)
            }
            ServerEvent::Advisor {
                id, state, error, ..
            } => {
                let label = match state {
                    crate::protocol::AdvisorState::Consulting => "Consulting Fable",
                    crate::protocol::AdvisorState::Reviewed => "Fable reviewed the work",
                    crate::protocol::AdvisorState::Declined => "Fable declined to advise",
                    _ if error.as_deref() == Some("stopped") => "Fable consult stopped",
                    _ => "Fable unavailable",
                };
                let index = self.notice(id, label.into(), at)?;
                self.rows[index].advisor = Some(Box::new(event.clone()));
                Some(index)
            }
            // Rows of the retired overseer session; nothing sends them now.
            ServerEvent::CmdrNote { .. } => None,
            ServerEvent::CmdrRelay { id, from, event } => {
                let original = match event {
                    RelayedEvent::Text {
                        id: original,
                        delta,
                    } => {
                        let (index, row) = self.put(Kind::Notice, id.clone().into());
                        row.text.clone_from(delta);
                        row.relay = Some(Relay {
                            from: from.clone(),
                            original: original.clone(),
                            gone: false,
                        });
                        row.at = row.at.or(at);
                        return Some(index);
                    }
                    RelayedEvent::Tool { id, .. }
                    | RelayedEvent::Permission { id, .. }
                    | RelayedEvent::ToolResult { id, .. }
                    | RelayedEvent::PermissionResolved { id, .. } => id.clone(),
                    _ => return None,
                };
                let mut payload = serde_json::to_value(event).ok()?;
                let object = payload.as_object_mut()?;
                object.insert("id".to_owned(), id.clone().into());
                for key in ["replaces", "parent", "fold"] {
                    if let Some(value) = object.get_mut(key)
                        && let Some(inner) = value.as_str()
                    {
                        *value = format!("{}:{inner}", from.session_id).into();
                    }
                }
                let body: ServerEvent = serde_json::from_value(payload).ok()?;
                let state = (self.live, self.group.take());
                let index = self.apply_at(&body, at);
                (self.live, self.group) = state;
                let index = index?;
                self.rows[index].relay = Some(Relay {
                    from: from.clone(),
                    original,
                    gone: false,
                });
                Some(index)
            }
            ServerEvent::CmdrRelayEnd { id } => {
                let index = [Kind::Permission, Kind::Tool, Kind::Notice]
                    .iter()
                    .find_map(|kind| self.lookup(*kind, id))?;
                self.rows[index].relay.as_mut()?.gone = true;
                Some(index)
            }
            ServerEvent::Status { state } => {
                self.status = state.clone();
                if *state == Status::Idle {
                    self.finish()
                } else {
                    None
                }
            }
            ServerEvent::TurnEnd { ok, .. } => {
                let ended = self.finish();
                if !ok
                    && let Some((index, row)) =
                        self.rows.iter_mut().enumerate().rev().find(|(_, row)| {
                            !row.removed_from_queue() && (row.kind != Kind::Tool
                                || row
                                    .activities
                                    .iter()
                                    .any(|item| matches!(item, Activity::Tool(_))))
                        })
                    && row.kind == Kind::User
                    && let Some(user) = &mut row.user
                    && user.state.is_none()
                {
                    user.state = Some("Stopped before a reply");
                    return Some(index);
                }
                ended
            }
            ServerEvent::Error { message } => {
                self.break_group();
                let id = format!("error-{}", self.rows.len());
                let (index, row) = self.put(Kind::Error, id.into());
                row.text.clone_from(message);
                Some(index)
            }
            _ => None,
        }
    }

    fn activity_group(&mut self, id: &SharedString, parent: Option<&str>) -> usize {
        self.live = None;
        if let Some(index) = self.lookup(Kind::Tool, id) {
            return index;
        }
        let trailing_changes = self.rows.last().is_some_and(|row| row.kind == Kind::Change);
        let previous = self.rows.len().checked_sub(1 + usize::from(trailing_changes))
            .filter(|&index| self.rows[index].plain_tool_group());
        let index = if let Some(index) = parent.and_then(|parent| self.lookup(Kind::Tool, parent)) {
            index
        } else if let Some(index) = self.group.or(previous) {
            self.group = Some(index);
            index
        } else {
            let index = self.put(Kind::Tool, id.clone()).0;
            self.group = Some(index);
            index
        };
        self.index.insert((Kind::Tool, id.clone()), index);
        index
    }

    fn tool_mut(&mut self, index: usize, id: &str) -> Option<&mut Tool> {
        self.rows[index]
            .activities
            .iter_mut()
            .find_map(|item| match item {
                Activity::Tool(tool) if tool.id.as_ref() == id => Some(tool.as_mut()),
                _ => None,
            })
    }

    fn update_row(&mut self, event: &ServerEvent) -> Option<usize> {
        match event {
            ServerEvent::Tool { replaces: Some(replaces), .. } => {
                let index = self.lookup(Kind::Tool, replaces)?;
                self.tool_mut(index, replaces)?.replaced = true;
                Some(index)
            }
            ServerEvent::ToolResult { id, error, .. } => {
                let index = self.lookup(Kind::Tool, id)?;
                self.tool_mut(index, id)?.result = Some(Box::new(event.clone()));
                self.rows[index].tool_status =
                    Some(if error.is_some() { "Failed" } else { "Done" });
                Some(index)
            }
            ServerEvent::ToolNote { id, text } => {
                let index = self.lookup(Kind::Tool, id)?;
                self.tool_mut(index, id)?.note = Some(text.clone().into());
                Some(index)
            }
            ServerEvent::Receipt { id, receipt } => {
                let index = self.lookup(Kind::Assistant, id)?;
                self.rows[index].receipt = Some(std::rc::Rc::new(receipt.clone()));
                Some(index)
            }
            ServerEvent::Tldr { id, text, words } => {
                let index = self.lookup(Kind::Assistant, id)?;
                self.rows[index].tldr = Some((text.clone().into(), *words));
                Some(index)
            }
            ServerEvent::Delivered { id } => {
                let index = self.lookup(Kind::User, id)?;
                let row = &mut self.rows[index];
                let user = row.user.as_mut()?;
                if user.state == Some("Queued") {
                    user.state = None;
                    row.delivered_at = Some(std::time::Instant::now());
                }
                Some(index)
            }
            ServerEvent::Unqueued {
                id,
                unsent,
                retryable,
            } => {
                let index = self.lookup(Kind::User, id)?;
                let user = self.rows[index].user.as_mut()?;
                user.state = Some(if unsent.is_some() {
                    "Not sent"
                } else {
                    "Removed from queue"
                });
                user.retryable = retryable.unwrap_or_default();
                Some(index)
            }
            ServerEvent::PermissionResolved {
                id,
                allow,
                cancelled,
                elsewhere,
                ..
            } => {
                let index = self.lookup(Kind::Permission, id)?;
                let permission = self.rows[index].permission.as_mut()?;
                permission.outcome = Some(
                    match (cancelled.is_some(), elsewhere.unwrap_or(false), *allow) {
                        (true, _, _) => "Cancelled",
                        (_, true, _) => "Answered elsewhere",
                        (_, _, true) => "Allowed",
                        _ => "Denied",
                    },
                );
                if permission.request.is_some() {
                    permission.resolved = Some(Box::new(event.clone()));
                }
                Some(index)
            }
            _ => None,
        }
    }

    fn defer_update(&mut self, event: &ServerEvent) {
        const DEFERRED_MAX: usize = 512;
        if self.deferred.len() == DEFERRED_MAX {
            self.deferred.pop_front();
        }
        self.deferred.push_back(event.clone());
    }

    fn notice(&mut self, id: &str, text: String, at: Option<f64>) -> Option<usize> {
        self.break_group();
        let (index, row) = self.put(Kind::Notice, id.to_owned().into());
        row.text = text;
        row.at = at;
        Some(index)
    }

    pub(super) fn lookup(&self, kind: Kind, id: &str) -> Option<usize> {
        self.index.get(&(kind, SharedString::from(id))).copied()
    }

    pub(super) fn reveal_index(&self, id: &str) -> Option<usize> {
        let tool = self.lookup(Kind::Tool, id.strip_prefix("g:").unwrap_or(id));
        let permission = self.lookup(Kind::Permission, id.strip_prefix("perm:").unwrap_or(id));
        tool.filter(|&index| {
            permission.is_none()
                || self.rows[index].activities.iter().any(|item| {
                    matches!(item, Activity::Tool(tool) if tool.id == id && self.shows_tool(tool))
                })
        })
            .or(permission)
            .or_else(|| self.lookup(Kind::Change, id.strip_prefix("chg:")?))
            .or_else(|| {
                self.rows.iter().position(|row| {
                    !row.removed_from_queue()
                        && (row.id == id || row.changes.iter().any(|change| change.id == id))
                })
            })
    }

    pub(super) fn shows_tool(&self, tool: &Tool) -> bool {
        !tool.replaced
            && (tool.parent.is_some()
                || tool.detail.as_ref().is_some_and(|detail| !matches!(detail, ToolDetail::Diff { .. }))
                || self.lookup(Kind::Permission, &tool.id).is_none())
    }

    fn put(&mut self, kind: Kind, id: SharedString) -> (usize, &mut Row) {
        self.put_row(kind, id, matches!(kind, Kind::User | Kind::Change))
    }

    // New rows go above a trailing change strip so it stays at the end of its turn;
    // a prompt or update header (`end`) opens a new turn below it, as the web's `slot()`.
    fn put_row(&mut self, kind: Kind, id: SharedString, end: bool) -> (usize, &mut Row) {
        if let Some(&index) = self.index.get(&(kind, id.clone())) {
            return (index, &mut self.rows[index]);
        }
        let index = match self.rows.len().checked_sub(1) {
            Some(last) if !end && self.rows[last].kind == Kind::Change => {
                for value in self.index.values_mut().chain(self.group.as_mut()).chain(self.live.as_mut()) {
                    if *value >= last {
                        *value += 1;
                    }
                }
                last
            }
            _ => self.rows.len(),
        };
        self.index.insert((kind, id.clone()), index);
        self.rows.insert(index, Row::new(kind, id));
        (index, &mut self.rows[index])
    }

    fn break_group(&mut self) {
        self.live = None;
        self.group = None;
    }

    pub(super) fn group_is_live(&self, index: usize) -> bool {
        self.group == Some(index) && self.status == Status::Working
    }

    fn finish(&mut self) -> Option<usize> {
        self.group = None;
        let index = self.live.take()?;
        self.announcement = Some(self.rows[index].text.clone().into());
        Some(index)
    }

    // Walks the turn that holds row `end` backwards and folds every render of a file the turn shows again later.
    // Runs only when a delivery arrives, so its cost is one turn per show_image, review or image line.
    pub(super) fn fold_shown(&mut self, end: usize) {
        use super::shown::{delivered_by, media_of, reply_keys, shown_later};
        let Self { rows, root, refolded, .. } = self;
        let refolded = refolded.get_mut();
        let mut later = HashSet::new();
        for row in rows.iter_mut().take(end + 1).rev() {
            if row.kind == Kind::User || row.wake {
                break;
            }
            if row.relay.is_some() {
                continue;
            }
            if row.kind == Kind::Assistant {
                later.extend(reply_keys(&row.text, root));
                continue;
            }
            for item in row.activities.iter_mut().rev() {
                let Activity::Tool(tool) = item else {
                    continue;
                };
                if !tool.dup && shown_later(media_of(tool, root), &later) {
                    tool.dup = true;
                    refolded.push(tool.id.clone());
                }
                later.extend(delivered_by(tool, root));
            }
        }
    }

    pub fn set_snapshot_status(&mut self, status: Status) {
        if status == Status::Idle {
            self.break_group();
        }
        self.status = status;
        self.announcement = None;
    }

    pub(crate) fn discard_prefix(&mut self, count: usize) {
        self.rows.drain(..count);
        self.live = self.live.and_then(|index| index.checked_sub(count));
        self.group = self.group.and_then(|index| index.checked_sub(count));
        self.reindex();
    }

    fn reindex(&mut self) {
        self.index.clear();
        for (index, row) in self.rows.iter().enumerate() {
            self.index.insert((row.kind, row.id.clone()), index);
            for item in &row.activities {
                self.index.insert((Kind::Tool, item.id().clone()), index);
            }
        }
    }

    pub fn prepend(&mut self, mut older: Self) -> (usize, HashSet<usize>) {
        let mut changed = HashSet::new();
        if older.rows.last().is_some_and(Row::plain_tool_group)
            && let Some(first) = self.rows.first_mut().filter(|row| row.plain_tool_group())
            && let Some(mut previous) = older.rows.pop()
        {
            previous
                .activities
                .retain(|item| !first.activities.iter().any(|new| new.id() == item.id()));
            previous.activities.append(&mut first.activities);
            first.activities = previous.activities;
            first.first_seq = previous.first_seq.or(first.first_seq);
            changed.insert(0);
        }
        older.rows.retain_mut(|row| {
            let Some(&index) = self.index.get(&(row.kind, row.id.clone())) else {
                return true;
            };
            let current = &mut self.rows[index];
            match row.kind {
                Kind::Assistant => {
                    let added = row.text.len();
                    current.open = current
                        .open
                        .drain()
                        .map(|key| {
                            key.parse::<usize>()
                                .map_or(key, |offset| (offset + added).to_string().into())
                        })
                        .collect();
                    current.text.insert_str(0, &row.text);
                    if current.receipt.is_none() {
                        current.receipt = row.receipt.take();
                    }
                    if current.tldr.is_none() {
                        current.tldr = row.tldr.take();
                    }
                    changed.insert(index);
                }
                Kind::Change => {
                    // Keep the loaded strip's position and the cards' first-seen order.
                    for new in current.changes.drain(..) {
                        if let Some(old) = row.changes.iter_mut().find(|old| old.id == new.id) {
                            *old = new;
                        } else {
                            row.changes.push(new);
                        }
                    }
                    current.changes = std::mem::take(&mut row.changes);
                    changed.insert(index);
                }
                _ => {}
            }
            false
        });
        let count = older.rows.len();
        if count > 0 {
            older.rows.append(&mut self.rows);
            self.rows = older.rows;
            self.live = self.live.map(|index| index + count);
            self.group = self.group.map(|index| index + count);
        }
        if count > 0 || changed.contains(&0) {
            self.reindex();
        }
        older.deferred.append(&mut self.deferred);
        for event in older.deferred {
            if let Some(index) = self.update_row(&event) {
                if index >= count {
                    changed.insert(index - count);
                }
            } else if self.deferred.len() < 512 {
                self.deferred.push_back(event);
            }
        }
        // A turn the page cut in two: its delivery may sit below while the earlier renders of that file arrive on this page.
        let opens = self.rows[count..].iter().position(|row| row.kind == Kind::User || row.wake);
        if count > 0 && opens != Some(0) {
            self.fold_shown(count + opens.unwrap_or(self.rows.len() - count) - 1);
        }
        (count, changed)
    }
}
