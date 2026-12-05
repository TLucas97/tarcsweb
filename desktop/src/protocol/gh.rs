//! GitHub pane messages, hand-written to match main's `server/protocol.ts` (GhState … gh-diff); this tree's
//! generated `wire.rs` predates them, so they travel as `ServerMessage::Unknown` / `ClientMessage::Unknown`.

use super::FileDiff;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum GhKind {
    Changes,
    Prs,
    Issues,
    Branches,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct GhCheck {
    pub name: String,
    /// 'pass' | 'fail' | 'pending' | 'skipped'
    pub state: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhCurrentPr {
    pub number: u64,
    pub title: String,
    pub url: String,
    /// 'open' | 'draft' | 'merged' | 'closed'
    pub state: String,
    pub checks: Vec<GhCheck>,
    /// 'approved' | 'changes' | 'required' | null
    pub review: Option<String>,
    pub review_requests: u64,
    /// 'yes' | 'conflict' | 'unknown'
    pub mergeable: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct GhRepo {
    pub owner: String,
    pub name: String,
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct GhCounts {
    pub prs: u64,
    pub issues: u64,
    pub branches: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhState {
    /// 'missing' | 'logged-out' | 'ok'
    pub gh: String,
    pub repo: Option<GhRepo>,
    pub remote: Option<String>,
    pub root: Option<String>,
    pub branch: Option<String>,
    pub default_branch: Option<String>,
    pub upstream: Option<String>,
    pub upstream_remote: Option<String>,
    pub ahead: u64,
    pub behind: u64,
    pub dirty: u64,
    pub pr: Option<GhCurrentPr>,
    pub counts: GhCounts,
    pub busy: bool,
    pub at: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct GhPrItem {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub branch: String,
    pub author: String,
    pub draft: bool,
    /// 'requested' | 'approved' | 'changes' | null
    pub review: Option<String>,
    /// 'pass' | 'fail' | 'pending' | null
    pub checks: Option<String>,
    pub mine: bool,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhIssueItem {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub labels: Vec<String>,
    pub assigned_to_me: bool,
    pub comments: u64,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhBranchItem {
    pub name: String,
    pub current: bool,
    pub is_default: bool,
    pub worktree: Option<String>,
    pub updated_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhFileChange {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    /// 'modified' | 'added' | 'deleted' | 'renamed' | 'untracked' | 'conflict'
    pub status: String,
    pub staged: bool,
    pub add: Option<u64>,
    pub del: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhCommit {
    pub sha: String,
    pub subject: String,
    pub author: String,
    pub at: String,
    pub files: Vec<GhFileChange>,
    pub more_files: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhChanges {
    pub files: Vec<GhFileChange>,
    pub more_files: u64,
    pub commits: Vec<GhCommit>,
    pub more_commits: u64,
    pub base: Option<String>,
}

/// A loaded list, or the server's error for it (`{ kind, error }`).
#[derive(Clone, Debug, PartialEq)]
pub enum GhList {
    Changes(GhChanges),
    Prs(Vec<GhPrItem>),
    Issues(Vec<GhIssueItem>),
    Branches(Vec<GhBranchItem>),
    Error(String),
}

/// `{ side: 'work' | 'staged' | 'untracked', path, oldPath? } | { side: 'commit', sha, path, oldPath? }`
#[derive(Clone, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhDiffSpec {
    pub side: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha: Option<String>,
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
}

impl GhDiffSpec {
    /// The web's request key is `JSON.stringify(spec)`, so key order follows the TS literal: side, sha, path, oldPath.
    pub fn key(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum GhAction {
    Fetch,
    Pull,
    Push,
    Checkout { branch: String },
    CreateBranch { branch: String },
    CheckoutPr { number: u64 },
    CreatePr { draft: bool },
    OpenBranch { branch: String },
    OpenPr { number: u64 },
    DeleteBranch { branch: String },
}

impl GhAction {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Fetch => "fetch",
            Self::Pull => "pull",
            Self::Push => "push",
            Self::Checkout { .. } => "checkout",
            Self::CreateBranch { .. } => "create-branch",
            Self::CheckoutPr { .. } => "checkout-pr",
            Self::CreatePr { .. } => "create-pr",
            Self::OpenBranch { .. } => "open-branch",
            Self::OpenPr { .. } => "open-pr",
            Self::DeleteBranch { .. } => "delete-branch",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type")]
pub enum GhClientMessage {
    #[serde(rename = "gh-load", rename_all = "camelCase")]
    Load {
        session_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        fresh: Option<bool>,
    },
    #[serde(rename = "gh-list", rename_all = "camelCase")]
    List { session_id: String, kind: GhKind },
    #[serde(rename = "gh-action", rename_all = "camelCase")]
    Action { session_id: String, req: String, action: GhAction },
    #[serde(rename = "gh-diff", rename_all = "camelCase")]
    Diff { session_id: String, key: String, req: String, spec: GhDiffSpec },
}

impl GhClientMessage {
    pub fn session_id(&self) -> &str {
        match self {
            Self::Load { session_id, .. } | Self::List { session_id, .. }
            | Self::Diff { session_id, .. } | Self::Action { session_id, .. } => session_id,
        }
    }

    pub fn wire(&self, view_root: Option<&str>) -> super::ClientMessage {
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(path) = view_root
            && let Some(object) = value.as_object_mut()
        {
            object.insert("viewRoot".into(), Value::String(path.into()));
        }
        super::ClientMessage::Unknown(value)
    }
}

#[derive(Clone, Debug)]
pub enum GhServerMessage {
    State { session_id: String, state: GhState },
    List { session_id: String, kind: GhKind, list: GhList },
    Done { session_id: String, req: String, error: Option<String>, url: Option<String>, state: Option<GhState>, opened: Option<String> },
    Diff { session_id: String, key: String, req: String, diff: Option<FileDiff>, error: Option<String> },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListWire {
    session_id: String,
    kind: GhKind,
    #[serde(default)]
    items: Option<Value>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DoneWire {
    session_id: String,
    req: String,
    error: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    state: Option<GhState>,
    #[serde(default)]
    opened: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DiffWire {
    session_id: String,
    key: String,
    req: String,
    diff: Option<FileDiff>,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StateWire {
    session_id: String,
    state: GhState,
}

impl GhServerMessage {
    /// Reads a gh-* answer from an untyped server message; anything else is None.
    pub fn parse(raw: &Value) -> Option<Self> {
        fn from<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
            serde_json::from_value(v.clone()).ok()
        }
        Some(match raw.get("type")?.as_str()? {
            "gh-state" => {
                let w: StateWire = from(raw)?;
                Self::State { session_id: w.session_id, state: w.state }
            }
            "gh-list" => {
                let w: ListWire = from(raw)?;
                let list = match (w.error, w.items) {
                    (Some(error), _) => GhList::Error(error),
                    (None, Some(items)) => match w.kind {
                        GhKind::Changes => GhList::Changes(from(&items)?),
                        GhKind::Prs => GhList::Prs(from(&items)?),
                        GhKind::Issues => GhList::Issues(from(&items)?),
                        GhKind::Branches => GhList::Branches(from(&items)?),
                    },
                    (None, None) => return None,
                };
                Self::List { session_id: w.session_id, kind: w.kind, list }
            }
            "gh-done" => {
                let w: DoneWire = from(raw)?;
                Self::Done { session_id: w.session_id, req: w.req, error: w.error, url: w.url, state: w.state, opened: w.opened }
            }
            "gh-diff" => {
                let w: DiffWire = from(raw)?;
                Self::Diff { session_id: w.session_id, key: w.key, req: w.req, diff: w.diff, error: w.error }
            }
            _ => return None,
        })
    }
}
