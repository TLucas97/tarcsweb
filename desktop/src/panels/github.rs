//! GitHub pane of the side panel, ported from main's `web/src/GitHubPane.tsx` (CSS refs: `web/src/styles.css` `.ghp-*`).

use crate::i18n::{tr, trf};
use super::{PanelId, WorkState};
use crate::{
    protocol::{
        FileDiff, Status,
        gh::{
            GhAction, GhBranchItem, GhClientMessage, GhCurrentPr, GhDiffSpec, GhFileChange, GhIssueItem, GhKind, GhList,
            GhPrItem, GhServerMessage, GhState,
        },
    },
    shell::Desktop,
    theme::{Appearance, CODE_FONT, Palette, TypeRole, dialog as kit},
};
use gpui::{
    Anchor, AnyElement, AppContext as _, BoxShadow, Context, Entity, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, ParentElement, Pixels, Role, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::ButtonVariants as _,
    diff::{DiffInlineUnit, DiffMode, DiffSide, DiffState},
    dialog::{Cancel, Confirm as ConfirmAction},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
    sync::Arc,
    time::Duration,
};

pub(super) const POLL: Duration = Duration::from_secs(30);
pub(super) const POLL_LITE: Duration = Duration::from_secs(120);
const DIFFS_MAX: usize = 12;
const BUSY_WHY: &str = "Available once the agent finishes";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    List,
    Tree,
}

#[derive(Clone)]
pub(super) struct Act {
    pub req: String,
    pub src: String,
    pub kind: &'static str,
    pub done: bool,
    pub error: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone)]
pub(super) struct DiffEntry {
    pub diff: Option<Arc<FileDiff>>,
    pub error: Option<String>,
    pub stale: bool,
}

#[derive(Default)]
pub(super) struct GhView {
    pub state: Option<GhState>,
    pub lists: HashMap<GhKind, (GhList, bool)>,
    pub act: Option<Act>,
    pub diffs: HashMap<String, DiffEntry>,
    diff_order: Vec<String>,
    pub diff_req: HashMap<String, String>,
}

/// A file picked in full screen: its row key, the file, what to diff and where it sits.
#[derive(Clone)]
pub(super) struct Picked {
    pub k: String,
    pub f: GhFileChange,
    pub spec: GhDiffSpec,
    pub place: String,
}

/// The full-screen diff column's viewer, fed from the picked file's loaded diff.
pub(super) struct DiffColumn {
    pub state: Entity<DiffState>,
    pub shown: Option<(String, Arc<FileDiff>)>,
    pub changed: Vec<(DiffSide, usize)>,
    pub syntax: bool,
}

pub(crate) struct GithubPane {
    by: HashMap<String, GhView>,
    pub(super) kind: GhKind,
    pub(super) mode: Mode,
    pub(super) toggled: HashSet<String>,
    pub(super) tree_motion: Option<(String, std::time::Instant)>,
    pub(super) picked: Option<(String, Picked)>,
    pub(super) pr_open: Option<bool>,
    pr_motion: Option<std::time::Instant>,
    pr_seen: usize,
    pr_number: u64,
    loaded: Option<(String, u64)>,
    asked: HashSet<(String, GhKind)>,
    activity: Option<String>,
    poll: Option<(String, bool, gpui::Task<()>)>,
    pub(super) diff: Option<DiffColumn>,
    pub(super) miss: Option<String>,
    fixture: Vec<GhServerMessage>,
    confirm: Option<ConfirmOpen>,
    pub(super) picker: Option<BranchPicker>,
    tabs_focus: RefCell<HashMap<GhKind, FocusHandle>>,
    tabs_width: Cell<Pixels>,
}

#[derive(Clone)]
struct ConfirmOpen {
    id: u64,
    session: String,
    cwd: Option<String>,
    branch: Option<String>,
    tree_free: bool,
}

/// The branch picker's open popover: its search box and the subscription that redraws the list as it changes.
pub(super) struct BranchPicker {
    pub input: Entity<gpui_component::input::InputState>,
    _changes: gpui::Subscription,
    rows_focus: RefCell<HashMap<String, FocusHandle>>,
    scroll: ScrollHandle,
}

#[derive(IntoElement)]
struct BranchList {
    rows: Vec<AnyElement>,
    scroll: ScrollHandle,
}

#[derive(IntoElement)]
struct GithubLayout(gpui::WeakEntity<Desktop>);

impl gpui::RenderOnce for GithubLayout {
    fn render(self, window: &mut Window, cx: &mut gpui::App) -> impl IntoElement {
        let wide = window.viewport_size().width >= super::WORK_NARROW;
        self.0.update(cx, |app, cx| app.render_github_layout(wide, cx))
            .unwrap_or_else(|_| gpui::Empty.into_any_element())
    }
}

impl gpui::RenderOnce for BranchList {
    fn render(self, window: &mut Window, _: &mut gpui::App) -> impl IntoElement {
        div().id("gh-blist").role(Role::Menu).aria_label(tr("Branches"))
            .max_h(px(320.).min(window.viewport_size().height * 0.5))
            .overflow_y_scroll().track_scroll(&self.scroll).children(self.rows)
    }
}
/// Capture-only: `TARCSWEB_GPUI_GH_FIXTURE` names a JSON file `{state, lists: {kind: items | {error}}, diffs: {path: FileDiff}}`
/// that answers gh-* requests locally, so shots never reach git, gh or GitHub. Once the variable is set nothing
/// gh-* reaches the server: a missing or broken file answers every request with its error.
fn fixture_answer(message: &GhClientMessage, view_root: Option<&str>) -> Option<GhServerMessage> {
    static FIXTURE: std::sync::OnceLock<Option<Result<serde_json::Value, String>>> = std::sync::OnceLock::new();
    let fixture = FIXTURE
        .get_or_init(|| {
            let path = std::env::var_os("TARCSWEB_GPUI_GH_FIXTURE")?;
            Some(
                std::fs::read_to_string(&path)
                    .map_err(|e| e.to_string())
                    .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
                    .map_err(|e| format!("GitHub capture fixture {} is unusable: {e}", path.to_string_lossy())),
            )
        })
        .as_ref()?;
    let parsed = fixture.as_ref().ok().and_then(|fixture| {
        let fixture = match view_root {
            Some(path) => fixture.get("views")?.get(path)?,
            None => fixture,
        };
        let body = match message {
            GhClientMessage::Load { session_id, .. } => serde_json::json!({ "type": "gh-state", "sessionId": session_id, "state": fixture["state"] }),
            GhClientMessage::List { session_id, kind } => {
                let name = serde_json::to_value(kind).ok()?;
                let list = &fixture["lists"][name.as_str()?];
                match list.get("error") {
                    Some(error) => serde_json::json!({ "type": "gh-list", "sessionId": session_id, "kind": name, "error": error }),
                    None => serde_json::json!({ "type": "gh-list", "sessionId": session_id, "kind": name, "items": list }),
                }
            }
            GhClientMessage::Diff { session_id, key, req, spec } => {
                let diff = fixture["diffs"].get(&spec.path).cloned().unwrap_or(serde_json::Value::Null);
                serde_json::json!({ "type": "gh-diff", "sessionId": session_id, "key": key, "req": req, "diff": diff })
            }
            GhClientMessage::Action { session_id, req, .. } => {
                serde_json::json!({ "type": "gh-done", "sessionId": session_id, "req": req, "error": null })
            }
        };
        GhServerMessage::parse(&body)
    });
    let error = match fixture {
        Err(error) => error.clone(),
        Ok(_) => "The GitHub capture fixture has no valid answer for this request.".to_owned(),
    };
    Some(parsed.unwrap_or_else(|| match message {
        GhClientMessage::Load { session_id, .. } => GhServerMessage::State {
            session_id: session_id.clone(),
            state: GhState {
                gh: "ok".into(),
                repo: None,
                remote: None,
                root: None,
                branch: None,
                default_branch: None,
                upstream: None,
                upstream_remote: None,
                ahead: 0,
                behind: 0,
                dirty: 0,
                pr: None,
                counts: crate::protocol::gh::GhCounts { prs: 0, issues: 0, branches: 0 },
                busy: false,
                at: 0.,
                error: Some(error),
            },
        },
        GhClientMessage::List { session_id, kind } => GhServerMessage::List { session_id: session_id.clone(), kind: *kind, list: GhList::Error(error) },
        GhClientMessage::Diff { session_id, key, req, .. } => {
            GhServerMessage::Diff { session_id: session_id.clone(), key: key.clone(), req: req.clone(), diff: None, error: Some(error) }
        }
        GhClientMessage::Action { session_id, req, .. } => {
            GhServerMessage::Done { session_id: session_id.clone(), req: req.clone(), error: Some(error), url: None, state: None, opened: None }
        }
    }))
}

impl Default for GithubPane {
    fn default() -> Self {
        Self {
            by: HashMap::new(),
            // Capture-only: TARCSWEB_GPUI_GH_LIST=prs|issues|branches opens that list first.
            kind: std::env::var("TARCSWEB_GPUI_GH_LIST").ok().and_then(|k| serde_json::from_value(serde_json::Value::String(k)).ok()).unwrap_or(GhKind::Changes),
            mode: Mode::Tree,
            toggled: HashSet::new(),
            tree_motion: None,
            picked: None,
            pr_open: None,
            pr_motion: None,
            pr_seen: 0,
            pr_number: 0,
            loaded: None,
            asked: HashSet::new(),
            activity: None,
            poll: None,
            diff: None,
            miss: None,
            fixture: Vec::new(),
            confirm: None,
            picker: None,
            tabs_focus: RefCell::default(),
            tabs_width: Cell::new(px(440.)),
        }
    }
}

impl GithubPane {
    pub(super) fn view(&self, session: &str) -> Option<&GhView> {
        self.by.get(session)
    }

    /// The PR card follows its checks until clicked; more failing checks or another PR hand it back to them.
    fn follow_pr(&mut self, state: &GhState) {
        let failing = state.pr.as_ref().map_or(0, |pr| pr.checks.iter().filter(|c| c.state == "fail").count());
        let number = state.pr.as_ref().map_or(0, |pr| pr.number);
        if failing > self.pr_seen || number != self.pr_number {
            if self.pr_open.unwrap_or(self.pr_seen > 0) != (failing > 0) {
                self.pr_motion = Some(std::time::Instant::now());
            }
            self.pr_open = None;
        }
        (self.pr_seen, self.pr_number) = (failing, number);
    }

    /// Applies one gh-* answer the way main's store.ts does.
    fn apply(&mut self, message: GhServerMessage) {
        let state = match &message {
            GhServerMessage::State { state, .. } => Some(state.clone()),
            GhServerMessage::Done { state, .. } => state.clone(),
            _ => None,
        };
        if let Some(state) = state {
            self.follow_pr(&state);
        }
        match message {
            GhServerMessage::State { session_id, state } => {
                let v = self.by.entry(session_id).or_default();
                // A slow load answered after a newer gh-done must not roll the state back.
                if v.state.as_ref().is_none_or(|old| old.at <= state.at) {
                    v.state = Some(state);
                }
            }
            GhServerMessage::List { session_id, kind, list } => {
                self.asked.remove(&(session_id.clone(), kind));
                let v = self.by.entry(session_id).or_default();
                v.lists.insert(kind, (list, false));
                if kind == GhKind::Changes {
                    v.diffs.values_mut().for_each(|d| d.stale = true);
                }
            }
            GhServerMessage::Diff { session_id, key, req, diff, error } => {
                let v = self.by.entry(session_id).or_default();
                if v.diff_req.get(&key) != Some(&req) {
                    return;
                }
                // An unchanged answer keeps the old Arc, so the viewer does not redraw every poll.
                let diff = match v.diffs.get(&key).and_then(|d| d.diff.clone()) {
                    Some(old) if diff.as_ref().is_some_and(|new| serde_json::to_value(new).ok() == serde_json::to_value(&*old).ok()) => Some(old),
                    _ => diff.map(Arc::new),
                };
                v.diffs.insert(key.clone(), DiffEntry { diff, error, stale: false });
                v.diff_order.retain(|k| k != &key);
                v.diff_order.push(key);
                while v.diff_order.len() > DIFFS_MAX {
                    let old = v.diff_order.remove(0);
                    v.diffs.remove(&old);
                    // Without this a re-picked evicted file would wait on a request it never sends.
                    v.diff_req.remove(&old);
                }
            }
            GhServerMessage::Done { session_id, req, error, url, state, .. } => {
                let v = self.by.entry(session_id).or_default();
                if let Some(state) = state {
                    v.state = Some(state);
                }
                if let Some(act) = v.act.as_mut().filter(|a| a.req == req) {
                    act.done = true;
                    act.error = error.clone();
                    act.url = url;
                }
                // Even a failed pull or switch can change the working tree, so changes always reload.
                for (kind, (_, stale)) in v.lists.iter_mut() {
                    if error.is_none() || *kind == GhKind::Changes {
                        *stale = true;
                    }
                }
            }
        }
    }
}

// ---- pure helpers ported from GitHubPane.tsx ----

pub(super) fn plural(n: u64, one: &str) -> String {
    let key = match (one, n == 1) {
        ("file", true) => "{n} file",
        ("file", false) => "{n} files",
        ("changed file", true) => "{n} changed file",
        ("changed file", false) => "{n} changed files",
        ("commit", true) => "{n} commit",
        ("commit", false) => "{n} commits",
        ("skill", true) => "{n} skill",
        ("skill", false) => "{n} skills",
        _ => return format!("{n} {one}{}", if n == 1 { "" } else { "s" }),
    };
    trf(key, &[("n", &n)])
}

pub(super) fn num(n: u64) -> String {
    let s = n.to_string();
    let separator = if crate::i18n::pt_br() { '.' } else { ',' };
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(separator);
        }
        out.push(c);
    }
    out
}

fn remote_of(s: &GhState) -> Option<&str> {
    if s.upstream.is_some() { s.upstream_remote.as_deref() } else { s.remote.as_deref() }
}
fn on_default(s: &GhState) -> bool {
    s.branch.is_some() && s.branch == s.default_branch
}
fn can_pr(s: &GhState) -> bool {
    s.gh == "ok" && s.repo.is_some() && s.branch.is_some() && !on_default(s) && s.pr.is_none() && remote_of(s).is_some()
}
fn from_remote(s: &GhState) -> Option<String> {
    remote_of(s).map(|r| trf("from {remote}", &[("remote", &r)]))
}

/// Not a git repository: no GitHub remote and no branch of any kind.
pub(super) fn no_git(s: &GhState) -> bool {
    s.repo.is_none() && s.branch.is_none() && s.upstream.is_none() && s.default_branch.is_none() && s.counts.branches == 0
}

fn bad_branch(name: &str) -> Option<&'static str> {
    (name.is_empty() || name.len() > 250 || name.starts_with('-') || name.chars().any(char::is_whitespace))
        .then_some(tr("Branch names cannot be empty, start with \"-\", contain spaces or be longer than 250 characters."))
}

struct Primary {
    label: String,
    sub: Option<String>,
    action: Option<GhAction>,
}

/// One next step from the state, in the spec's order: busy, pull, push or publish, open a PR, fetch.
fn primary(s: &GhState) -> Option<Primary> {
    let p = |label: String, sub: Option<String>, action: Option<GhAction>| Some(Primary { label, sub, action });
    if s.repo.is_none() {
        return if s.upstream.is_some() { p(tr("Fetch").into(), from_remote(s), Some(GhAction::Fetch)) } else { None };
    }
    if s.busy {
        return p(tr("An agent is working").into(), Some(tr("Available once it finishes").into()), None);
    }
    if s.behind > 0 {
        return p(trf("Pull {commits}", &[("commits", &plural(s.behind, "commit"))]), from_remote(s), Some(GhAction::Pull));
    }
    if s.ahead > 0 {
        return p(trf("Push {commits}", &[("commits", &plural(s.ahead, "commit"))]), remote_of(s).map(|r| trf("to {remote}", &[("remote", &r)])), Some(GhAction::Push));
    }
    if s.branch.is_some() && s.upstream.is_none() && !on_default(s) && let Some(remote) = &s.remote {
        return p(tr("Publish branch").into(), Some(trf("to {remote}", &[("remote", &remote)])), Some(GhAction::Push));
    }
    if can_pr(s) && s.upstream.is_some() {
        return p(tr("Create pull request").into(), None, Some(GhAction::CreatePr { draft: false }));
    }
    p(tr("Fetch").into(), from_remote(s), Some(GhAction::Fetch))
}

#[derive(Clone)]
pub(super) struct Confirm {
    title: String,
    body: String,
    action: String,
    danger: bool,
}

fn confirm_for(a: &GhAction, s: &GhState, pr_branch: Option<&str>) -> Option<Confirm> {
    let br = s.branch.clone().unwrap_or_else(|| tr("the current commit").into());
    let remote = remote_of(s);
    let refused = if s.dirty > 0 {
        trf(if s.dirty == 1 {
            " {n} changed file is not committed, so it is refused until you commit or stash them."
        } else {
            " {n} changed files are not committed, so it is refused until you commit or stash them."
        }, &[("n", &s.dirty)])
    } else {
        String::new()
    };
    let c = |title: String, action: &str, body: String, danger: bool| Some(Confirm { title, body, action: action.into(), danger });
    match a {
        GhAction::Fetch => None,
        GhAction::Pull => {
            let upstream = s.upstream.as_ref()?;
            let what = if s.behind > 0 { plural(s.behind, "commit") } else { tr("new commits").into() };
            let dirty = if s.dirty > 0 { trf(" You have {files}; git stops if the pull would overwrite one.", &[("files", &plural(s.dirty, "changed file"))]) } else { String::new() };
            c(trf("Pull {commits} into {branch}?", &[("commits", &what), ("branch", &br)]), tr("Pull"), format!("{}{dirty}", trf("Brings the commits from {upstream} into the files in this session's folder.", &[("upstream", upstream)])), false)
        }
        GhAction::Push => {
            let remote = remote?;
            match &s.upstream {
                Some(upstream) => {
                    let def = if on_default(s) { trf(" {branch} is the default branch.", &[("branch", &br)]) } else { String::new() };
                    c(trf("Push {commits} to {upstream}?", &[("commits", &plural(s.ahead, "commit")), ("upstream", &upstream)]), tr("Push"), format!("{}{def}", trf("Sends {commits} from {branch} to {remote} on GitHub.", &[("commits", &plural(s.ahead, "commit")), ("branch", &br), ("remote", &remote)])), on_default(s))
                }
                None => c(trf("Publish {branch} to {remote}?", &[("branch", &br), ("remote", &remote)]), tr("Publish"), trf("Creates {branch} on {remote} and sends its commits there, so they show on GitHub.", &[("branch", &br), ("remote", &remote)]), false),
            }
        }
        GhAction::Checkout { branch } => c(trf("Switch to {branch}?", &[("branch", &branch)]), tr("Switch"), format!("{}{refused}", trf("Replaces the files in this session's folder with the ones on {branch}.", &[("branch", branch)])), false),
        GhAction::CheckoutPr { number } => {
            let named = pr_branch.map(|b| format!("{b}, ")).unwrap_or_default();
            c(trf("Check out PR #{n}?", &[("n", &number)]), tr("Check out"), trf("Switches this session's folder to {named}the pull request's branch, and replaces its files with that branch's.{refused}", &[("named", &named), ("refused", &refused)]), false)
        }
        GhAction::CreateBranch { branch } => c(
            trf("Create branch {branch} from {base}?", &[("branch", &branch), ("base", &br)]),
            tr("Create branch"),
            trf("Creates {branch} at the current commit and switches this session's folder to it. Changed files stay as they are; nothing goes to GitHub.", &[("branch", &branch)]),
            false,
        ),
        GhAction::CreatePr { draft } => {
            let what = if *draft { tr("draft pull request") } else { tr("pull request") };
            let remote = remote?;
            let push_first = if s.upstream.is_none() || s.ahead > 0 { trf(" It pushes {branch} to {remote} first.", &[("branch", &br), ("remote", &remote)]) } else { String::new() };
            let into = s.default_branch.clone().unwrap_or_else(|| tr("the default branch").into());
            Some(Confirm { title: trf("Create {what} from {branch} into {base}?", &[("what", &what), ("branch", &br), ("base", &into)]), action: trf("Create {what}", &[("what", &what)]), body: format!("{}{push_first}", trf("Opens a {what} on GitHub with the commits on {branch}.", &[("what", &what), ("branch", &br)])), danger: false })
        }
        GhAction::OpenBranch { branch } => c(
            trf("Open {branch} in a new session?", &[("branch", &branch)]),
            tr("Open"),
            trf("Creates a separate folder (a git worktree) on {branch} and opens a new session there. This session's folder does not change. Deleting that session with its worktree removes the folder; the branch stays.", &[("branch", &branch)]),
            false,
        ),
        GhAction::OpenPr { number } => c(
            trf("Open PR #{n} in a new session?", &[("n", &number)]),
            tr("Open"),
            trf("Downloads the pull request into a local branch {branch} (or updates it), creates a separate folder on it and opens a new session there. This session's folder does not change.", &[("branch", &format!("pr/{number}"))]),
            false,
        ),
        GhAction::DeleteBranch { branch } => c(
            trf("Delete branch {branch}?", &[("branch", &branch)]),
            tr("Delete"),
            tr("Deletes the local branch. Its copy on GitHub stays. A branch with commits that are not merged is not deleted.").into(),
            true,
        ),
    }
}

fn running_label(kind: &str) -> &'static str {
    match kind {
        "fetch" => tr("Fetching"),
        "pull" => tr("Pulling"),
        "push" => tr("Pushing"),
        "checkout" => tr("Switching"),
        "create-branch" => tr("Creating branch"),
        "checkout-pr" => tr("Checking out"),
        "create-pr" => tr("Creating pull request"),
        "delete-branch" => tr("Deleting"),
        _ => tr("Opening"),
    }
}

fn list_name(kind: GhKind) -> &'static str {
    match kind {
        GhKind::Changes => tr("Changes"),
        GhKind::Prs => tr("Pull requests"),
        GhKind::Issues => tr("Issues"),
        GhKind::Branches => tr("Branches"),
    }
}

fn pr_state_name(state: &str) -> &'static str {
    match state {
        "draft" => tr("Draft"),
        "merged" => tr("Merged"),
        "closed" => tr("Closed"),
        _ => tr("Open"),
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Tone {
    Plain,
    Bad,
    Ok,
}

/// The one status the PR summary line shows: what most needs attention first.
fn pr_status(pr: &GhCurrentPr) -> (String, Tone) {
    let fail = pr.checks.iter().filter(|c| c.state == "fail").count() as u64;
    let wait = pr.checks.iter().filter(|c| c.state == "pending").count() as u64;
    if pr.state == "merged" || pr.state == "closed" {
        return (pr_state_name(&pr.state).into(), Tone::Plain);
    }
    if fail > 0 {
        return (trf(if fail == 1 { "{n} check failing" } else { "{n} checks failing" }, &[("n", &fail)]), Tone::Bad);
    }
    if pr.mergeable == "conflict" {
        return (tr("Conflicts").into(), Tone::Bad);
    }
    if pr.review.as_deref() == Some("changes") {
        return (tr("Changes requested").into(), Tone::Bad);
    }
    if wait > 0 {
        return (trf(if wait == 1 { "{n} check running" } else { "{n} checks running" }, &[("n", &wait)]), Tone::Plain);
    }
    if pr.review.as_deref() == Some("approved") {
        return (tr("Approved").into(), Tone::Ok);
    }
    if pr.state == "draft" {
        return (tr("Draft").into(), Tone::Plain);
    }
    if !pr.checks.is_empty() {
        return (tr("Checks passed").into(), Tone::Ok);
    }
    (tr("Open").into(), Tone::Plain)
}

/// main's bits.tsx `ago`: now, Nm, Nh today, yesterday, then a short date.
pub(super) fn ago_iso(iso: &str) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
    iso_ms(iso).map_or_else(String::new, |at| super::relative_session_time(at, now))
}

fn iso_ms(s: &str) -> Option<i64> {
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0..4)?, n(5..7)?, n(8..10)?, n(11..13)?, n(14..16)?, n(17..19)?);
    let mut rest = s.get(19..)?;
    if let Some(frac) = rest.strip_prefix('.') {
        rest = frac.trim_start_matches(|c: char| c.is_ascii_digit());
    }
    let offset = match rest.as_bytes().first() {
        None | Some(b'Z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let h: i64 = rest.get(1..3)?.parse().ok()?;
            let m: i64 = rest.get(4..6).or(rest.get(3..5))?.parse().ok()?;
            (h * 3600 + m * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        _ => return None,
    };
    // Days from the civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some((days * 86_400 + h * 3600 + mi * 60 + se - offset) * 1000)
}

// ---- styling helpers (web tokens) ----

pub(super) fn tok(p: Palette, name: &str, fallback: Hsla) -> Hsla {
    p.appearance.color(name).unwrap_or(fallback)
}
pub(super) fn green(p: Palette) -> Hsla {
    tok(p, "--green", p.ink)
}
pub(super) fn coral_t(p: Palette) -> Hsla {
    p.accent.opacity(if p.appearance == Appearance::Carbon { 0.14 } else { 0.16 })
}
/// CSS `box-shadow: 0 0 0 1px` on a see-through box: a 1px line just outside it (a GPUI shadow would fill the box).
pub(super) fn outline(color: Hsla, radius: f32) -> gpui::Div {
    div().absolute().top(px(-1.)).left(px(-1.)).right(px(-1.)).bottom(px(-1.)).rounded(px(radius + 1.)).border_1().border_color(color)
}
pub(super) fn ring(color: Hsla) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), color).spread_radius(px(1.))]
}
pub(super) fn stroke_icon(path: &str, size: f32) -> gpui_component::Icon {
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 14 14"><path d="{path}" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/></svg>"#);
    gpui_component::Icon::empty().data(svg.as_bytes()).size(px(size))
}
pub(super) fn chevron(size: f32, right: bool) -> gpui_component::Icon {
    let d = if right { "M3.8 2.5 6.3 5 3.8 7.5" } else { "M2.5 3.8 5 6.3l2.5-2.5" };
    let svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="{d}" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/></svg>"#);
    gpui_component::Icon::empty().data(svg.as_bytes()).size(px(size))
}

pub(super) fn disclosure_turn(open: bool, elapsed: f32) -> f32 {
    let amount = crate::dock::css_out((elapsed / 160.).min(1.));
    if open { amount } else { 1. - amount }
}

pub(super) fn disclosure_frame() -> impl IntoElement {
    gpui::canvas(|_, _, _| (), |bounds, _, window, _| {
        if window.is_visible() && bounds.intersects(&window.content_mask().bounds) {
            window.request_animation_frame();
        }
    }).absolute().inset_0()
}
/// main's bits.tsx GitHubIcon (drawn at 16 px by `.sc-ri>svg`).
pub(crate) fn github_icon(size: f32) -> gpui_component::Icon {
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><path fill="currentColor" d="M8 .7a7.3 7.3 0 0 0-2.3 14.2c.4.1.5-.2.5-.4v-1.3c-2 .4-2.5-.9-2.5-.9-.3-.8-.8-1.1-.8-1.1-.7-.5 0-.5 0-.5.7.1 1.1.8 1.1.8.7 1.1 1.7.8 2.1.6.1-.5.3-.8.5-1-1.6-.2-3.3-.8-3.3-3.6 0-.8.3-1.5.8-2-.1-.2-.4-1 .1-2 0 0 .6-.2 2 .8a7 7 0 0 1 3.7 0c1.4-1 2-.8 2-.8.4 1 .2 1.8.1 2 .5.5.8 1.2.8 2 0 2.8-1.7 3.4-3.3 3.6.3.2.5.7.5 1.4v2c0 .2.1.5.5.4A7.3 7.3 0 0 0 8 .7z"/></svg>"#;
    gpui_component::Icon::empty().data(svg.as_bytes()).size(px(size))
}
const PR_ICON: &str = "M4.8 2.9a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM4.8 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM11.8 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM3.5 4.2v5.6M10.5 9.8V5.6a1.4 1.4 0 0 0-1.4-1.4H7M8.3 2.9 7 4.2l1.3 1.3";
const ISSUE_ICON: &str = "M12 7A5 5 0 1 1 2 7a5 5 0 0 1 10 0zM7.6 7a.6.6 0 1 1-1.2 0 .6.6 0 0 1 1.2 0z";
pub(super) const BRANCH_ICON: &str = "M5.3 2.9a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM5.3 11.1a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM11.3 4.4a1.3 1.3 0 1 1-2.6 0 1.3 1.3 0 0 1 2.6 0zM4 4.2v5.6M10 5.7c0 2.5-6 1.8-6 4.1";
const EXT_ICON: &str = "M5.6 3.2H3v7.8h7.8V8.4M8.2 2.6h3.2v3.2M11.4 2.6 6.6 7.4";
const X_ICON: &str = "M4 4l6 6M10 4l-6 6";

impl Desktop {
    pub(super) fn gh_session(&self) -> Option<&str> {
        self.store.current.as_deref()
    }

    /// The state with this session's live turn folded into busy, as the web pane does.
    pub(super) fn gh_state(&self) -> Option<GhState> {
        let mut state = self.github.view(self.gh_session()?)?.state.clone()?;
        state.busy |= self.store.active.transcript.status == Status::Working;
        Some(state)
    }

    pub(super) fn gh_kinds(state: &GhState) -> Vec<GhKind> {
        if state.gh == "ok" && state.repo.is_some() {
            vec![GhKind::Changes, GhKind::Prs, GhKind::Issues, GhKind::Branches]
        } else {
            vec![GhKind::Changes, GhKind::Branches]
        }
    }

    pub(super) fn gh_shown_kind(&self) -> GhKind {
        let kind = self.github.kind;
        match self.gh_state() {
            Some(state) if Self::gh_kinds(&state).contains(&kind) => kind,
            _ => GhKind::Changes,
        }
    }

    /// Failing checks on the branch's pull request, for the rail badge.
    pub(super) fn gh_failing(&self) -> usize {
        self.gh_session()
            .and_then(|id| self.github.view(id)?.state.as_ref()?.pr.as_ref())
            .map_or(0, |pr| pr.checks.iter().filter(|c| c.state == "fail").count())
    }

    fn gh_live(&self) -> bool {
        self.panel == PanelId::Github && !self.panel_ui.hidden && self.stress.is_none()
            && (self.store.connected() || (self.offline_replay && std::env::var_os("TARCSWEB_GPUI_GH_FIXTURE").is_some()))
    }

    pub(crate) fn github_root_changed(&mut self, session: &str, cx: &mut Context<Self>) {
        self.github.by.remove(session);
        self.github.asked.retain(|(id, _)| id != session);
        if !self.is_selected(session) {
            return;
        }
        self.github.loaded = None;
        self.github.poll = None;
        self.github.picked = None;
        self.github.picker = None;
        self.github.confirm = None;
        self.github.diff = None;
        self.github.kind = GhKind::Changes;
        self.github_sync(cx);
    }

    /// Reads gh-* answers off the socket and keeps the pane's requests in step.
    pub(crate) fn github_observe(&mut self, message: &crate::protocol::ServerMessage, cx: &mut Context<Self>) {
        if let crate::protocol::ServerMessage::Unknown(raw) = message
            && let Some(session) = raw["sessionId"].as_str()
            && raw["viewRoot"].as_str() == self.store.view_root(session)
            && let Some(gh) = GhServerMessage::parse(raw)
        {
            self.github.apply(gh);
            cx.notify();
        }
        if self.panel == PanelId::Github {
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = this.update(cx, |app, cx| app.github_sync(cx));
            });
        }
        // The saved tab can be Metrics at launch; the first messages after connecting load it.
        if self.panel == PanelId::Metrics {
            self.metrics_sync();
        }
    }

    /// A closed socket never answers what was sent on it (main's store.ts dropGhActs): actions end with the web's
    /// error, unanswered diffs and lists are asked again after the reconnect.
    pub(crate) fn github_disconnected(&mut self) {
        let pane = &mut self.github;
        for v in pane.by.values_mut() {
            if let Some(act) = v.act.as_mut().filter(|a| !a.done) {
                act.done = true;
                act.error = Some(tr("The connection dropped before an answer came. Check the state, then try again.").into());
            }
            let keys: Vec<String> = v.diff_req.keys().cloned().collect();
            for key in keys {
                match v.diffs.get_mut(&key) {
                    Some(entry) => entry.stale = true,
                    None => {
                        v.diff_req.remove(&key);
                    }
                }
            }
        }
        pane.asked.clear();
        pane.loaded = None;
        pane.poll = None;
    }

    fn gh_send(&mut self, message: GhClientMessage) -> bool {
        let root = self.store.view_root(message.session_id());
        if let Some(answer) = fixture_answer(&message, root) {
            self.github.fixture.push(answer);
            return true;
        }
        self.request(message.wire(root))
    }

    /// Applies answers a capture fixture queued, then lets the pane ask for what they unlocked.
    fn gh_drain(&mut self, cx: &mut Context<Self>) {
        if self.github.fixture.is_empty() {
            return;
        }
        for message in std::mem::take(&mut self.github.fixture) {
            self.github.apply(message);
        }
        cx.notify();
        self.github_sync(cx);
    }

    /// Loads on open, after a switch or reconnect, refreshes on agent activity and keeps the poll armed.
    pub(crate) fn github_sync(&mut self, cx: &mut Context<Self>) {
        // The same moments (session switch, reconnect, tab shown) reload the Metrics pane when it is the one open.
        self.metrics_sync();
        let session = self.gh_session().map(str::to_owned);
        let (Some(session), true) = (session, self.gh_live()) else {
            // Closed, hidden or offline: the next open loads again, as the web does on each return.
            self.github.poll = None;
            self.github.loaded = None;
            return;
        };
        let generation = self.store.connection_generation;
        if self.github.loaded.as_ref() != Some(&(session.clone(), generation)) {
            if self.github.loaded.as_ref().is_some_and(|(_, g)| *g != generation) {
                self.github.asked.clear();
            }
            self.github.loaded = Some((session.clone(), generation));
            self.gh_send(GhClientMessage::Load { session_id: session.clone(), fresh: None });
        }
        // The turn and the background agents both feed the server's busy, so a change in either reloads it.
        let working = self.store.active.transcript.status == Status::Working;
        let agents = match self.agent_state().0 {
            WorkState::Idle => "idle",
            WorkState::Running => "running",
            WorkState::Waiting => "waiting",
            WorkState::Failed => "failed",
            WorkState::Done => "done",
        };
        let activity = format!("{working}|{agents}");
        if self.github.activity.as_ref().is_some_and(|last| last != &activity) {
            if let Some(v) = self.github.by.get_mut(&session)
                && let Some((_, stale)) = v.lists.get_mut(&GhKind::Changes)
            {
                *stale = true;
            }
            self.gh_send(GhClientMessage::Load { session_id: session.clone(), fresh: Some(true) });
        }
        self.github.activity = Some(activity);

        let state = self.gh_state();
        let shown = self.gh_shown_kind();
        if state.as_ref().is_some_and(|s| !no_git(s)) {
            self.gh_need(&session, shown);
        }
        let pending = state.as_ref().and_then(|s| s.pr.as_ref()).is_some_and(|pr| pr.checks.iter().any(|c| c.state == "pending"));
        let lite = self.lite_mode();
        if !self.offline_replay && (pending || shown == GhKind::Changes) {
            if !self.github.poll.as_ref().is_some_and(|(id, l, _)| id == &session && *l == lite) {
                let every = if lite { POLL_LITE } else { POLL };
                let task = cx.spawn(async move |this, cx| loop {
                    cx.background_executor().timer(every).await;
                    let alive = this.update(cx, |app, _| {
                        let Some(session) = app.gh_session().map(str::to_owned) else { return };
                        if !app.window_visible || !app.gh_live() {
                            return;
                        }
                        app.gh_send(GhClientMessage::Load { session_id: session.clone(), fresh: None });
                        if app.gh_shown_kind() == GhKind::Changes {
                            app.gh_send(GhClientMessage::List { session_id: session, kind: GhKind::Changes });
                        }
                    });
                    if alive.is_err() {
                        break;
                    }
                });
                self.github.poll = Some((session.clone(), lite, task));
            }
        } else {
            self.github.poll = None;
        }
        if self.panel_ui.expanded {
            self.gh_fixture_pick(&session);
            self.gh_sync_diff(&session, cx);
        }
        self.gh_drain(cx);
    }

    /// Capture-only: `TARCSWEB_GPUI_GH_PICK=path` selects that working-tree file in full screen, as a click would.
    fn gh_fixture_pick(&mut self, session: &str) {
        let Ok(path) = std::env::var("TARCSWEB_GPUI_GH_PICK") else { return };
        if self.github.picked.is_some() {
            return;
        }
        let Some((GhList::Changes(ch), _)) = self.github.view(session).and_then(|v| v.lists.get(&GhKind::Changes)) else { return };
        let Some(f) = ch.files.iter().find(|f| f.path == path).cloned() else { return };
        let (pre, side, place) = if f.staged { ("s:", "staged", tr("Staged")) } else { ("w:", if f.status == "untracked" { "untracked" } else { "work" }, tr("Not staged")) };
        let spec = GhDiffSpec { side: side.into(), sha: None, path: f.path.clone(), old_path: f.old_path.clone().filter(|_| f.staged) };
        let k = format!("{pre}f:{}>{}", f.old_path.as_deref().unwrap_or(""), f.path);
        self.github.picked = Some((session.to_owned(), Picked { k, f, spec, place: place.into() }));
    }

    /// A list loads the first time it shows and again once an action made it stale.
    fn gh_need(&mut self, session: &str, kind: GhKind) {
        let fresh = self.github.by.get(session).and_then(|v| v.lists.get(&kind)).is_some_and(|(_, stale)| !stale);
        let key = (session.to_owned(), kind);
        if fresh || self.github.asked.contains(&key) {
            return;
        }
        if self.gh_send(GhClientMessage::List { session_id: session.to_owned(), kind }) {
            self.github.asked.insert(key);
        }
    }

    fn gh_sync_diff(&mut self, session: &str, cx: &mut Context<Self>) {
        let Some((_, picked)) = self.github.picked.clone().filter(|(id, _)| id == session) else {
            return;
        };
        let key = picked.spec.key();
        let v = self.github.by.entry(session.to_owned()).or_default();
        let entry = v.diffs.get(&key).cloned();
        // A stale diff stays on screen while it reloads; a missing one is asked for once.
        let ask = match &entry {
            Some(e) => e.stale,
            None => !v.diff_req.contains_key(&key),
        };
        if ask {
            let req = format!("gpui-gh-{:016x}", rand::random::<u64>());
            v.diff_req.insert(key.clone(), req.clone());
            if let Some(e) = v.diffs.get_mut(&key) {
                e.stale = false;
            }
            let spec = picked.spec.clone();
            if !self.gh_send(GhClientMessage::Diff { session_id: session.to_owned(), key: key.clone(), req, spec }) {
                self.github.by.entry(session.to_owned()).or_default().diff_req.remove(&key);
            }
        }
        let Some(diff) = entry.and_then(|e| e.diff) else { return };
        let column = self.github.diff.get_or_insert_with(|| DiffColumn {
            state: cx.new(|cx| {
                DiffState::new([], cx).with_context_lines(None).with_inline_unit(Some(DiffInlineUnit::Word)).with_inline_max_line_length(1000)
            }),
            shown: None,
            changed: Vec::new(),
            syntax: false,
        });
        let one_side = diff.created || super::diff::deleted(&diff);
        let mode = if !self.panel_ui.diff_unified && !one_side { DiffMode::Split } else { DiffMode::Unified };
        if column.state.read(cx).mode() != mode {
            column.state.update(cx, |s, cx| s.set_mode(mode, cx));
        }
        if column.shown.as_ref().is_some_and(|(k, d)| k == &key && Arc::ptr_eq(d, &diff)) {
            return;
        }
        let (chunks, _) = super::diff::hunks(&diff, &Default::default());
        column.syntax = chunks.iter().map(|c| c.lines.len()).sum::<usize>() <= 4000;
        column.changed.clear();
        for chunk in &chunks {
            let (mut old, mut new) = (chunk.old.max(1), chunk.new.max(1));
            for (kind, _) in &chunk.lines {
                match kind {
                    crate::protocol::DiffLineValueField1::Add => {
                        column.changed.push((DiffSide::Modified, new));
                        new += 1;
                    }
                    crate::protocol::DiffLineValueField1::Remove => {
                        column.changed.push((DiffSide::Original, old));
                        old += 1;
                    }
                    _ => (old, new) = (old + 1, new + 1),
                }
            }
        }
        let files = super::diff::document(&diff, &chunks, column.syntax);
        column.shown = Some((key, diff));
        column.state.update(cx, |state, cx| state.set_files(files, cx));
    }

    pub(super) fn gh_select_list(&mut self, kind: GhKind, cx: &mut Context<Self>) {
        self.github.kind = kind;
        self.github_sync(cx);
        cx.notify();
    }

    pub(super) fn gh_reload(&mut self, kind: Option<GhKind>) {
        let Some(session) = self.gh_session().map(str::to_owned) else { return };
        match kind {
            None => self.gh_send(GhClientMessage::Load { session_id: session, fresh: Some(true) }),
            Some(kind) => self.gh_send(GhClientMessage::List { session_id: session, kind }),
        };
    }

    fn gh_running(&self) -> bool {
        self.gh_session().and_then(|id| self.github.view(id)?.act.as_ref()).is_some_and(|a| !a.done)
    }

    /// Every action that changes the repository waits for a confirm dialog; Fetch runs at once.
    pub(super) fn gh_run(&mut self, src: String, action: GhAction, pr_branch: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.gh_state() else { return };
        if self.gh_running() {
            return;
        }
        if action == GhAction::Fetch {
            return self.gh_act(src, action, cx);
        }
        if confirm_for(&action, &state, pr_branch.as_deref()).is_none() { return; }
        let Some(session) = self.gh_session().map(str::to_owned) else { return };
        // The target is fixed when the dialog opens; GitHubPane.tsx:296-297 closes it on a new session or branch,
        // and on busy unless the action leaves this folder alone.
        let open = ConfirmOpen {
            id: rand::random(),
            cwd: self.store.selected().map(|s| s.cwd.clone()),
            session,
            branch: state.branch.clone(),
            tree_free: matches!(action, GhAction::OpenBranch { .. } | GhAction::OpenPr { .. } | GhAction::DeleteBranch { .. }),
        };
        self.github.confirm = Some(open.clone());
        let this = cx.entity().downgrade();
        let palette = self.palette;
        let cancel_focus = cx.focus_handle();
        let confirm_focus = cx.focus_handle();
        let closing = std::rc::Rc::new(std::cell::Cell::new(false));
        window.open_dialog(cx, move |dialog, window, cx| {
            let c = confirm_for(&action, &state, pr_branch.as_deref()).expect("validated GitHub action");
            let (this, src, action, open) = (this.clone(), src.clone(), action.clone(), open.clone());
            let valid = this.upgrade().is_some_and(|app| app.read(cx).gh_confirm_valid(&open));
            let (close_this, close_id) = (this.clone(), open.id);
            let closed = closing.clone();
            let clear = move |cx: &mut gpui::App| {
                closed.set(true);
                let _ = close_this.update(cx, |app, _| {
                    if app.github.confirm.as_ref().is_some_and(|c| c.id == close_id) {
                        app.github.confirm = None;
                    }
                });
            };
            if !valid && !closing.replace(true) {
                let clear = clear.clone();
                window.defer(cx, move |window, cx| {
                    clear(cx);
                    window.close_dialog(cx);
                });
            }
            let cancel = cancel_focus.clone();
            let accept = confirm_focus.clone();
            let confirm = if c.danger {
                kit::danger_button("confirm-ok", c.action.clone(), palette, cx)
            } else {
                kit::primary_button("confirm-ok", c.action.clone(), palette, cx)
            };
            kit::compact_frame(dialog, 460., palette, window, cx)
                .overlay_closable(false)
                .on_ok(move |_, _, cx| {
                    let _ = this.update(cx, |app, cx| {
                        if app.gh_confirm_valid(&open) {
                            app.gh_act_in(&open.session, src.clone(), action.clone(), cx);
                        }
                    });
                    true
                })
                .on_close(move |_, _, cx| clear(cx))
                .child(
                    kit::compact_body(c.title.clone(), Some(c.body.clone().into()), palette).child(
                        kit::actions()
                            .child(
                                kit::secondary_button("confirm-cancel", tr("Cancel"), palette)
                                    .track_focus(&cancel_focus)
                                    .on_click(move |_, window, cx| cancel.dispatch_action(&Cancel, window, cx)),
                            )
                            .child(confirm.track_focus(&confirm_focus).on_click(move |_, window, cx| {
                                accept.dispatch_action(&ConfirmAction { secondary: false }, window, cx);
                            })),
                    ),
                )
        });
    }

    /// Still the session, folder and branch the dialog was opened on, and not blocked by a busy turn.
    fn gh_confirm_valid(&self, open: &ConfirmOpen) -> bool {
        let Some(state) = self.gh_state() else { return false };
        self.github.confirm.as_ref().is_some_and(|c| c.id == open.id)
            && self.gh_session() == Some(open.session.as_str())
            && self.store.selected().map(|s| &s.cwd) == open.cwd.as_ref()
            && state.branch == open.branch
            && (open.tree_free || !state.busy)
    }

    fn gh_act(&mut self, src: String, action: GhAction, cx: &mut Context<Self>) {
        let Some(session) = self.gh_session().map(str::to_owned) else { return };
        self.gh_act_in(&session, src, action, cx);
    }

    fn gh_act_in(&mut self, session: &str, src: String, action: GhAction, cx: &mut Context<Self>) {
        if self.store.view_root(session).is_some() {
            return;
        }
        let session = session.to_owned();
        if self.github.view(&session).and_then(|v| v.act.as_ref()).is_some_and(|a| !a.done) {
            return;
        }
        let req = format!("gpui-gh-{:016x}", rand::random::<u64>());
        let bad = match &action {
            GhAction::Checkout { branch } | GhAction::CreateBranch { branch } => bad_branch(branch),
            _ => None,
        };
        let kind = action.name();
        let ok = bad.is_none() && self.gh_send(GhClientMessage::Action { session_id: session.clone(), req: req.clone(), action });
        let error = (!ok).then(|| bad.unwrap_or(tr("Not connected to the server.")).to_owned());
        self.github.by.entry(session).or_default().act = Some(Act { req, src, kind, done: !ok, error, url: None });
        cx.notify();
        self.gh_drain(cx);
    }

    fn gh_dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.gh_session().map(str::to_owned)
            && let Some(v) = self.github.by.get_mut(&id)
        {
            v.act = None;
        }
        cx.notify();
    }

    /// The prompt goes after the unsent draft as its own paragraph (main's Composer.tsx draft sink, restoreDraft).
    fn gh_draft(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.composer.update(cx, |editor, cx| {
            let value = editor.value().to_string();
            let gap = if value.trim().is_empty() || value.ends_with("\n\n") {
                ""
            } else if value.ends_with('\n') {
                "\n"
            } else {
                "\n\n"
            };
            let end = value.len();
            editor.set_selected_range(end..end, cx);
            editor.replace(format!("{gap}{text}"), window, cx);
            editor.focus(window, cx);
        });
        self.sync_composer_edit_text(cx);
    }

    /// Opens the branch picker with an empty search and loads the branch list; a second press closes it.
    fn gh_toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.github.picker.take().is_some() {
            cx.notify();
            return;
        }
        let input = cx.new(|cx| gpui_component::input::InputState::new(window, cx).placeholder(tr("Find or create a branch")));
        let changes = cx.subscribe_in(&input, window, |app, _, event: &gpui_component::input::InputEvent, window, cx| match event {
            gpui_component::input::InputEvent::Change => cx.notify(),
            gpui_component::input::InputEvent::PressEnter { .. } => app.gh_picker_enter(window, cx),
            _ => {}
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        self.github.picker = Some(BranchPicker {
            input, _changes: changes, rows_focus: RefCell::default(), scroll: ScrollHandle::new(),
        });
        if let Some(id) = self.gh_session().map(str::to_owned) {
            self.gh_need(&id, GhKind::Branches);
        }
        self.gh_drain(cx);
        cx.notify();
    }

    fn gh_picker_query(&self, cx: &gpui::App) -> String {
        self.github.picker.as_ref().map(|p| p.input.read(cx).value().trim().to_owned()).unwrap_or_default()
    }

    fn gh_branches(&self) -> Option<Result<&[GhBranchItem], &str>> {
        match self.github.view(self.gh_session()?)?.lists.get(&GhKind::Branches)? {
            (GhList::Branches(items), _) => Some(Ok(items)),
            (GhList::Error(error), _) => Some(Err(error)),
            _ => None,
        }
    }

    /// GitHubPane.tsx BranchPicker onEnter: the exact or only match switches, otherwise a valid new name is created.
    fn gh_picker_enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.gh_state() else { return };
        let running = self.gh_running();
        if state.busy || running {
            return;
        }
        let query = self.gh_picker_query(cx);
        let items = self.gh_branches().and_then(Result::ok).unwrap_or_default();
        let shown: Vec<&GhBranchItem> = items.iter().filter(|b| b.name.to_lowercase().contains(&query.to_lowercase())).take(100).collect();
        let hit = shown.iter().find(|b| b.name == query).or(if shown.len() == 1 { shown.first() } else { None });
        let exact = items.iter().any(|b| b.name == query);
        let action = match hit {
            Some(b) if b.worktree.is_none() => (!b.current).then(|| GhAction::Checkout { branch: b.name.clone() }),
            _ if !query.is_empty() && !exact && bad_branch(&query).is_none() => Some(GhAction::CreateBranch { branch: query }),
            _ => return,
        };
        self.github.picker = None;
        if let Some(action) = action {
            self.gh_run("picker".into(), action, None, window, cx);
        }
        cx.notify();
    }

    fn gh_branch_popover(&self, state: &GhState, blocked: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let Some(picker) = &self.github.picker else { return div().into_any_element() };
        let query = self.gh_picker_query(cx);
        let list = self.gh_branches();
        let items = list.and_then(Result::ok).unwrap_or_default();
        let shown: Vec<&GhBranchItem> = items.iter().filter(|b| b.name.to_lowercase().contains(&query.to_lowercase())).take(100).collect();
        let exact = items.iter().any(|b| b.name == query);
        let invalid = (!query.is_empty()).then(|| bad_branch(&query)).flatten();
        let mut enabled = Vec::new();
        let mut handles = picker.rows_focus.borrow_mut();
        handles.retain(|name, _| name.is_empty() || shown.iter().any(|branch| &branch.name == name));
        let dim = |t: String| div().px(px(10.)).py(px(6.)).text_size(meta).line_height(gpui::relative(1.45)).text_color(p.muted).child(t);
        // .mi: padding 7px 10px, radius 8; disabled at half opacity (styles.css:307, 453)
        let row = |id: gpui::SharedString, off: bool| {
            div()
                .id(id)
                .flex()
                .flex_col()
                .w_full()
                .px(px(10.))
                .py(px(7.))
                .rounded(px(8.))
                .when(off, |d| d.opacity(0.5))
                .when(!off, |d| d.cursor_pointer().hover(|d| d.bg(p.soft)))
        };
        let tag = |t: &'static str| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .h(px(20.))
                .px(px(7.))
                .rounded_full()
                .relative()
                .child(outline(p.line2, 10.))
                .text_color(p.muted)
                .text_size(self.text_scale.size(TypeRole::Caption))
                .child(t)
        };
        let mut rows = match list {
            None => vec![self.gh_wait(tr("Loading branches…")).px(px(10.)).into_any_element()],
            Some(Err(error)) => vec![dim(error.to_owned()).into_any_element()],
            Some(Ok(_)) if shown.is_empty() && query.is_empty() => vec![dim(tr("No local branches.").into()).into_any_element()],
            Some(Ok(_)) => shown.iter().enumerate().map(|(index, b)| {
                    let off = blocked || b.worktree.is_some();
                    let tip = match &b.worktree {
                        Some(tree) => trf("Checked out in {path}", &[("path", &tree)]),
                        None if b.current => tr("The current branch").into(),
                        None => trf("Switch to {branch}", &[("branch", &b.name)]),
                    };
                    let (name, current) = (b.name.clone(), b.current);
                    row(format!("gh-pick-{}", b.name).into(), off)
                        .role(Role::MenuItem)
                        .aria_label(b.name.clone())
                        .when(current, |d| d.bg(p.soft))
                        .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .min_w_0()
                                .child(div().min_w_0().truncate().font_family(CODE_FONT).child(b.name.clone()))
                                .when(b.current, |d| d.child(tag(tr("current"))))
                                .when(b.is_default, |d| d.child(tag(tr("default"))))
                                .when(b.worktree.is_some(), |d| d.child(tag("worktree"))),
                        )
                        .when(!off, |d| {
                            let focus = handles.entry(name.clone()).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone();
                            enabled.push((index, focus.clone()));
                            d.track_focus(&focus).focus_visible(|d| d.bg(p.hover))
                            .on_click(cx.listener(move |app, _, window, cx| {
                                app.github.picker = None;
                                if !current {
                                    app.gh_run("picker".into(), GhAction::Checkout { branch: name.clone() }, None, window, cx);
                                }
                                cx.notify();
                            }))
                        }).into_any_element()
                }).collect(),
        };
        let create = (!query.is_empty() && !exact).then(|| {
            let off = blocked || invalid.is_some();
            let branch = query.clone();
            let sub = invalid.map(str::to_owned).unwrap_or_else(|| trf("From {branch}", &[("branch", &state.branch.as_deref().unwrap_or(tr("the current commit")))]));
            row("gh-pick-create".into(), off)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .min_w_0()
                        .child(stroke_icon(BRANCH_ICON, 14.).text_color(p.muted))
                        .child(tr("Create branch"))
                        .child(div().min_w_0().truncate().font_family(CODE_FONT).child(query.clone())),
                )
                .child(div().text_size(meta).line_height(gpui::relative(1.3)).text_color(p.muted).child(sub))
                .when(!off, |d| {
                    let focus = handles.entry(String::new()).or_insert_with(|| cx.focus_handle().tab_stop(true)).clone();
                    enabled.push((rows.len(), focus.clone()));
                    d.track_focus(&focus).focus_visible(|d| d.bg(p.hover))
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.github.picker = None;
                        app.gh_run("picker".into(), GhAction::CreateBranch { branch: branch.clone() }, None, window, cx);
                        cx.notify();
                    }))
                }).into_any_element()
        });
        rows.extend(create);
        let scroll = picker.scroll.clone();
        // .pop.ghp-bpick: 320px, padding 6, radius 12, ring line + soft drop shadow, 4px under the trigger (styles.css:292, 917)
        let panel = div()
            .id("gh-branch-picker")
            .w(px(320.))
            .p(px(6.))
            .rounded(px(12.))
            .bg(p.surface)
            .text_color(p.ink)
            .shadow(vec![
                BoxShadow::new(px(0.), px(0.), p.line).spread_radius(px(1.)),
                BoxShadow::new(px(0.), px(18.), gpui::black().opacity(0.12)).blur_radius(px(40.)).spread_radius(px(-18.)),
            ])
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                app.github.picker = None;
                cx.notify();
            }))
            .capture_key_down(cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                match event.keystroke.key.as_str() {
                    "escape" => {
                        app.github.picker = None;
                        cx.notify();
                    }
                    key @ ("up" | "down") if !enabled.is_empty() && !event.keystroke.modifiers.modified() => {
                        let at = enabled.iter().position(|(_, focus)| focus.is_focused(window));
                        let len = enabled.len();
                        let next = if key == "down" { at.map_or(0, |i| (i + 1) % len) }
                            else { at.map_or(len - 1, |i| (i + len - 1) % len) };
                        let (index, focus) = &enabled[next];
                        focus.focus(window, cx);
                        scroll.scroll_to_item(*index);
                    }
                    _ => return,
                };
                window.prevent_default();
                cx.stop_propagation();
            }))
            .child(div().mb(px(4.)).child(gpui_component::input::Input::new(&picker.input).appearance(false).bg(p.soft).rounded(px(8.)).px(px(10.)).py(px(7.))))
            .when(state.busy, |d| d.child(dim(tr("The agent is working. Switch branches once it finishes.").into())))
            .when(state.dirty > 0 && !state.busy, |d| d.child(dim(trf("{files}. Commit or stash them before switching.", &[("files", &plural(state.dirty, "changed file"))]))))
            .child(BranchList { rows, scroll: picker.scroll.clone() });
        div()
            .absolute()
            .top(px(40.))
            .left_0()
            .child(gpui::deferred(gpui::anchored().snap_to_window_with_margin(px(8.)).child(panel)).with_priority(2))
            .into_any_element()
    }

    // ---- render ----

    pub(super) fn render_github(&self, cx: &Context<Self>) -> AnyElement {
        GithubLayout(cx.weak_entity()).into_any_element()
    }

    fn render_github_layout(&self, wide_window: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let wide = self.panel_ui.expanded && wide_window;
        let root = div()
            .id("sc-github")
            .role(Role::TabPanel)
            .aria_label("GitHub")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .text_size(self.text_scale.size(TypeRole::Ui));
        let Some(state) = self.gh_state() else {
            return root.child(self.gh_wait(tr("Reading the repository…")).px(px(16.))).into_any_element();
        };
        if no_git(&state) {
            // .ghp-empty: padding 10px 16px, gap 6px (styles.css:871-872)
            return root
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.))
                        .px(px(16.))
                        .py(px(10.))
                        .child(div().font_weight(FontWeight::BOLD).child(tr("Not a git repository")))
                        .child(div().text_color(p.muted).line_height(gpui::relative(1.45)).child(
                            tr("This session\u{2019}s folder has no git repository, so there are no branches or pull requests to show."),
                        ))
                        .children(state.error.clone().map(|e| div().text_color(p.muted).text_size(self.text_scale.size(TypeRole::Meta)).child(e))),
                )
                .into_any_element();
        }
        let shown = self.gh_shown_kind();
        let detail = wide && shown == GhKind::Changes;
        let head = self.gh_head(&state, wide, cx);
        let lists = self.gh_lists(&state, shown, wide, wide_window, cx);
        if wide {
            // .ghp-in.wide: 300px | minmax(380px,460px) | 1fr (styles.css:1040-1041)
            return root
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(div().w(px(300.)).flex_none().border_r_1().border_color(p.line).child(head))
                        .child(
                            div()
                                .when(detail, |d| d.w(px(460.)).flex_none().border_r_1().border_color(p.line))
                                .when(!detail, |d| d.flex_1())
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(lists),
                        )
                        .when(detail, |row| row.child(self.gh_diff_column(&state, cx))),
                )
                .into_any_element();
        }
        root.child(head).child(lists).into_any_element()
    }

    pub(super) fn gh_wait(&self, text: &str) -> gpui::Div {
        // .ghp-wait: gap 8px, margin 8px 0, muted (styles.css:867)
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .my(px(8.))
            .text_color(self.palette.muted)
            .child(self.rail_led("gh-wait-led", crate::dock::led::LedPattern::Think))
            .child(text.to_owned())
    }

    pub(super) fn gh_col_head(&self, title: &'static str, flush: bool) -> gpui::Div {
        // .ghp-colh: 40px, padding 0 16px, border-bottom, fs-meta 600 muted (styles.css:1045)
        let p = self.palette;
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(40.))
            .px(px(16.))
            .when(!flush, |d| d.mx(px(-16.)))
            .border_b_1()
            .border_color(p.line)
            .bg(p.surface)
            .text_size(self.text_scale.size(TypeRole::Meta))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(p.muted)
            .child(title)
    }

    fn gh_head(&self, state: &GhState, wide: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.gh_session().unwrap_or_default().to_owned();
        let view = self.github.view(&session);
        let act = view.and_then(|v| v.act.clone());
        let running = act.as_ref().is_some_and(|a| !a.done);
        let remote_ok = state.gh == "ok" && state.repo.is_some();
        let read_only = self.store.selected_view_root().is_some();

        // Repo row: owner/name and the sync counts (.ghp-repo, .ghp-sync: styles.css:880-888).
        let repo = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .min_h(px(24.))
            .child(match &state.repo {
                Some(repo) => {
                    let url = repo.url.clone();
                    div()
                        .id("gh-repo-name")
                        .min_w_0()
                        .truncate()
                        .text_color(p.muted)
                        .cursor_pointer()
                        .tooltip({
                            let tip = trf("{name} · open on GitHub", &[("name", &format!("{}/{}", repo.owner, repo.name))]);
                            move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx)
                        })
                        .on_click(move |_, _, cx| cx.open_url(&url))
                        .child(
                            div()
                                .flex()
                                .child(repo.owner.clone())
                                .child(div().mx(px(2.)).text_color(tok(p, "--decor", p.faint)).child("/"))
                                .child(div().text_color(p.ink).font_weight(FontWeight::SEMIBOLD).child(repo.name.clone())),
                        )
                        .into_any_element()
                }
                None => div().text_color(p.ink).font_weight(FontWeight::SEMIBOLD).child(tr("Local repository")).into_any_element(),
            })
            .child({
                let on = |n: u64| if n > 0 { p.ink } else { p.faint };
                div()
                    .flex_none()
                    .flex()
                    .gap(px(8.))
                    .ml_auto()
                    .text_size(meta)
                    .text_color(p.faint)
                    .when(state.upstream.is_some(), |d| {
                        d.child(div().text_color(on(state.ahead)).child(format!("↑{}", state.ahead)))
                            .child(div().text_color(on(state.behind)).child(format!("↓{}", state.behind)))
                    })
                    .child(div().text_color(on(state.dirty)).child(format!("●{}", state.dirty)))
            });

        // Branch button and the next-step button with its menu (.ghp-act, .ghp-br, .ghp-prim, .ghp-more: styles.css:884-897).
        let blocked = state.busy || running;
        let branch_label = state.branch.clone().unwrap_or_else(|| tr("Detached HEAD").into());
        let branch_btn = div()
            .id("gh-branch")
            .w_full()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(36.))
            .px(px(10.))
            .rounded(px(9.))
            .relative()
            .child(outline(p.line2, 9.))
            .text_color(p.ink)
            .text_size(meta)
            .child(stroke_icon(BRANCH_ICON, 14.).text_color(p.muted))
            .child(div().flex_1().min_w_0().truncate().font_family(CODE_FONT).child(branch_label.clone()))
            .when(!read_only, |d| d.cursor_pointer().hover(|d| d.bg(p.soft))
                .child(chevron(10., false).text_color(p.muted)).tooltip({
                let tip = state.branch.as_ref().map_or_else(|| tr("Detached HEAD. Switch or create a branch").to_owned(), |b| trf("On {branch}. Switch or create a branch", &[("branch", b)]));
                move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx)
            }));
        let branch_picker = div()
            .relative()
            .w_full()
            .child(branch_btn.when(!read_only, |d| d.on_click(cx.listener(|app, _, window, cx| app.gh_toggle_picker(window, cx)))))
            .when(self.github.picker.is_some(), |d| d.child(self.gh_branch_popover(state, blocked, cx)));

        let actions = primary(state).filter(|_| !read_only).map(|prim| {
            let label = if running {
                format!("{}…", running_label(act.as_ref().map_or("", |a| a.kind)))
            } else {
                prim.label.clone()
            };
            let enabled = prim.action.is_some() && !running;
            let tip = prim.sub.as_ref().map_or(prim.label.clone(), |s| format!("{} {s}", prim.label));
            let action = prim.action.clone();
            let fill_hover = tok(p, "--fill-hover", p.fill);
            let main = div()
                .id("gh-primary")
                .flex_none()
                .min_w_0()
                .h(px(36.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .px(px(14.))
                .rounded(px(9.))
                .font_weight(FontWeight::SEMIBOLD)
                .whitespace_nowrap()
                .overflow_hidden()
                .when(enabled, |d| d.bg(p.fill).text_color(p.on_fill).cursor_pointer().hover(move |d| d.bg(fill_hover)))
                .when(!enabled, |d| d.bg(p.soft).text_color(p.muted))
                .when(running, |d| d.child(self.rail_led("gh-run-led", crate::dock::led::LedPattern::Think)))
                .child(div().min_w_0().truncate().child(label))
                .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                .when_some(action.filter(|_| enabled), |d, action| {
                    d.on_click(cx.listener(move |app, _, window, cx| app.gh_run("main".into(), action.clone(), None, window, cx)))
                });
            let s = state.clone();
            let desktop = cx.entity().downgrade();
            let more = gpui_component::button::Button::new("gh-more")
                .ghost()
                .size(px(36.))
                .rounded(px(9.))
                .bg(p.surface)
                .shadow(ring(p.line2))
                .text_color(p.muted)
                .disabled(running)
                .child(chevron(10., false))
                .tooltip(tr("More git actions"))
                .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                    menu = menu.min_w(px(300.));
                    let remote = remote_of(&s).map(str::to_owned);
                    let ahead = s.ahead > 0;
                    let push_off = s.busy || s.repo.is_none() || s.branch.is_none() || remote.is_none() || (s.upstream.is_some() && !ahead);
                    let pr_off = s.busy || !can_pr(&s);
                    let pr_why = if s.busy {
                        tr(BUSY_WHY).to_owned()
                    } else if s.branch.is_none() {
                        tr("No branch checked out").into()
                    } else if let Some(pr) = &s.pr {
                        trf("#{n} is already open", &[("n", &pr.number)])
                    } else if on_default(&s) {
                        tr("You are on the default branch").into()
                    } else if s.gh != "ok" || s.repo.is_none() || remote.is_none() {
                        tr("Needs the GitHub CLI and a GitHub remote").into()
                    } else if s.upstream.is_some() {
                        tr("Opens it from this branch").into()
                    } else {
                        trf("Pushes the branch to {remote} first", &[("remote", &remote.as_deref().unwrap_or_default())])
                    };
                    let pull_sub = if s.busy {
                        tr(BUSY_WHY).to_owned()
                    } else if s.upstream.is_none() {
                        tr("No upstream branch").into()
                    } else if s.behind > 0 {
                        trf("{commits} from {remote}", &[("commits", &plural(s.behind, "commit")), ("remote", &remote.as_deref().unwrap_or_default())])
                    } else {
                        tr("Up to date as of the last fetch").into()
                    };
                    let push_sub = if s.busy {
                        tr(BUSY_WHY).to_owned()
                    } else if s.repo.is_none() || remote.is_none() {
                        tr("No GitHub remote").into()
                    } else if s.branch.is_none() {
                        tr("No branch checked out").into()
                    } else if on_default(&s) {
                        trf("Pushes to the default branch, {branch}", &[("branch", &s.branch.as_deref().unwrap_or_default())])
                    } else if s.upstream.is_some() {
                        if ahead { trf("{commits} to {remote}", &[("commits", &plural(s.ahead, "commit")), ("remote", &remote.as_deref().unwrap_or_default())]) } else { tr("Nothing to push").into() }
                    } else {
                        trf("Pushes this branch to {remote}", &[("remote", &remote.as_deref().unwrap_or_default())])
                    };
                    let fetch_sub = remote.as_ref().map_or_else(|| tr("Downloads new commits from the remotes; your files stay as they are").to_owned(), |r| trf("Downloads new commits from {remote}; your files stay as they are", &[("remote", r)]));
                    let items: [(&str, String, bool, GhAction); 5] = [
                        (tr("Fetch"), fetch_sub, false, GhAction::Fetch),
                        (tr("Pull…"), pull_sub, s.busy || s.upstream.is_none(), GhAction::Pull),
                        (if s.upstream.is_some() { tr("Push…") } else { tr("Publish branch…") }, push_sub, push_off, GhAction::Push),
                        (tr("Create pull request…"), pr_why.clone(), pr_off, GhAction::CreatePr { draft: false }),
                        (tr("Create draft pull request…"), if pr_off { pr_why } else { tr("Reviewers are not asked yet").into() }, pr_off, GhAction::CreatePr { draft: true }),
                    ];
                    for (i, (label, sub, off, action)) in items.into_iter().enumerate() {
                        if i == 3 {
                            menu = menu.separator();
                        }
                        let desktop = desktop.clone();
                        menu = menu.item(
                            menu_item(label, sub, off, p).on_click(move |_, window, cx| {
                                let _ = desktop.update(cx, |app, cx| app.gh_run("more".into(), action.clone(), None, window, cx));
                            }),
                        );
                    }
                    menu
                });
            (main, more)
        });

        let act_row = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .min_w_0()
            // .ghp-br: flex 1 1 160px; full screen: its own row (styles.css:884, 1046)
            .child(div().flex_1().min_w(px(160.)).when(wide, |d| d.w_full().flex_none()).child(branch_picker))
            .children(actions.map(|(main, more)| div().flex().gap(px(6.)).child(main).child(more)));

        let head = div()
            .id("gh-head")
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(if wide { 12. } else { 8. }))
            .px(px(16.))
            .when(!wide, |d| d.pt(px(4.)).pb(px(12.)).max_h(px(420.)).overflow_y_scroll())
            .when(wide, |d| d.pb(px(20.)).flex_1().overflow_y_scroll())
            .when(wide, |d| d.child(self.gh_col_head(tr("Repository"), false)))
            .children(self.gh_notice(state, cx))
            .child(repo)
            .child(act_row)
            .children(self.gh_act_result(act.as_ref(), &["main", "more", "picker"], cx))
            .when(remote_ok && state.branch.is_some(), |d| d.child(self.gh_pr_box(state, wide, cx)));
        head.into_any_element()
    }

    fn gh_notice(&self, state: &GhState, cx: &Context<Self>) -> Option<AnyElement> {
        let p = self.palette;
        // .ghp-note: padding 10px 12px, radius 10, soft bg, gap 6 (styles.css:873-879)
        let note = |title: &str, body: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(p.soft)
                .child(div().font_weight(FontWeight::BOLD).child(title.to_owned()))
                .child(body)
                .into_any_element()
        };
        let text = |t: &str| div().text_color(p.muted).line_height(gpui::relative(1.45)).child(t.to_owned());
        Some(match state.gh.as_str() {
            "missing" => note(
                tr("GitHub CLI is not installed"),
                div()
                    .child(text(tr("Pull requests and issues come from the gh command. Install it from cli.github.com, then reopen this panel.")))
                    .child(
                        div()
                            .id("gh-install")
                            .mt(px(4.))
                            .text_color(p.ink)
                            .underline()
                            .cursor_pointer()
                            .child("cli.github.com ↗")
                            .on_click(|_, _, cx| cx.open_url("https://cli.github.com")),
                    )
                    .into_any_element(),
            ),
            "logged-out" => note(
                tr("GitHub CLI is logged out"),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .child(text(tr("Run this in a terminal, then reopen this panel:")))
                    .child(
                        // .ghp-cmd: padding 4px 4px 4px 10px, radius 8, surface, ring line
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.))
                            .pl(px(10.))
                            .pr(px(4.))
                            .py(px(4.))
                            .rounded(px(8.))
                            .bg(p.surface)
                            .shadow(ring(p.line))
                            .child(div().font_family(CODE_FONT).text_size(self.text_scale.size(TypeRole::Meta)).text_color(p.ink).child("gh auth login"))
                            .child(
                                gpui_component::button::Button::new("gh-copy-login")
                                    .ghost()
                                    .xsmall()
                                    .label(tr("Copy"))
                                    .tooltip(tr("Copy command"))
                                    .on_click(|_, _, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("gh auth login".into()))),
                            ),
                    )
                    .into_any_element(),
            ),
            _ if state.repo.is_none() => note(tr("No GitHub remote"), text(tr("This repository has no remote on GitHub, so only local branches show here.")).into_any_element()),
            _ => {
                let error = state.error.clone()?;
                // .ghp-note.bad: row, redT bg, coralD text (styles.css:876-877)
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.))
                    .px(px(12.))
                    .py(px(10.))
                    .rounded(px(10.))
                    .bg(tok(p, "--redT", p.red.opacity(0.12)))
                    .child(div().min_w_0().text_color(tok(p, "--coralD", p.red)).child(error))
                    .child(self.gh_go("gh-retry-state", tr("Try again"), false).on_click(cx.listener(|app, _, _, _| app.gh_reload(None))))
                    .into_any_element()
            }
        })
    }

    /// `.ghp-go`: 26px, padding 0 9px, radius 7, ring line2, fs-meta (styles.css:899-900).
    pub(super) fn gh_go(&self, id: impl Into<gpui::ElementId>, label: &str, off: bool) -> gpui::Stateful<gpui::Div> {
        let p = self.palette;
        div()
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .px(px(9.))
            .rounded(px(7.))
            .relative()
            .child(outline(if off { p.line } else { p.line2 }, 7.))
            .text_color(if off { p.faint } else { p.ink })
            .text_size(self.text_scale.size(TypeRole::Meta))
            .whitespace_nowrap()
            .when(!off, |d| d.cursor_pointer().hover(|d| d.bg(p.soft)))
            .child(label.to_owned())
    }

    fn gh_act_result(&self, act: Option<&Act>, srcs: &[&str], cx: &Context<Self>) -> Option<AnyElement> {
        let act = act.filter(|a| a.done && srcs.contains(&a.src.as_str()))?;
        let p = self.palette;
        let (bg, fg, text, link) = if let Some(error) = &act.error {
            (tok(p, "--redT", p.red.opacity(0.12)), tok(p, "--coralD", p.red), error.clone(), None)
        } else if act.kind == "open-branch" || act.kind == "open-pr" {
            (tok(p, "--greenT", green(p).opacity(0.12)), green(p), tr("Opened in a new session.").to_owned(), None)
        } else if act.kind == "create-pr" && act.url.is_some() {
            (tok(p, "--greenT", green(p).opacity(0.12)), green(p), tr("Pull request created.").to_owned(), act.url.clone())
        } else {
            return None;
        };
        // .ghp-err / .ghp-ok: padding 7px 6px 7px 10px, radius 8, fs-meta (styles.css:925-931)
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .pl(px(10.))
                .pr(px(6.))
                .py(px(7.))
                .rounded(px(8.))
                .bg(bg)
                .text_color(fg)
                .text_size(self.text_scale.size(TypeRole::Meta))
                .line_height(gpui::relative(1.45))
                .when(act.error.is_none(), |d| d.child(stroke_icon("M2.5 7.2l2.3 2.3 4.7-5", 12.)))
                .child(div().flex_1().min_w_0().child(text))
                .children(link.map(|url| {
                    div().id("gh-pr-created").underline().cursor_pointer().child(tr("Open on GitHub ↗")).on_click(move |_, _, cx| cx.open_url(&url))
                }))
                .child(
                    div()
                        .id(gpui::SharedString::from(format!("gh-x-{}", act.src)))
                        .flex_none()
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(6.))
                        .cursor_pointer()
                        .hover(move |d| d.bg(fg.opacity(0.12)))
                        .child(stroke_icon(X_ICON, 14.))
                        .on_click(cx.listener(|app, _, _, cx| app.gh_dismiss(cx))),
                )
                .into_any_element(),
        )
    }

    fn gh_chip(&self, text: String, tone: Tone) -> gpui::Div {
        // .ghp-chip: 22px, padding 0 8px, pill, ring line2, fs-caption (styles.css:958-960)
        let p = self.palette;
        let d = div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(22.))
            .px(px(8.))
            .rounded_full()
            .text_size(self.text_scale.size(TypeRole::Caption))
            .whitespace_nowrap();
        match tone {
            Tone::Plain => d.relative().child(outline(p.line2, 11.)).text_color(p.muted),
            Tone::Bad => d.bg(tok(p, "--redT", p.red.opacity(0.12))).text_color(tok(p, "--coralD", p.red)),
            Tone::Ok => d.bg(tok(p, "--greenT", green(p).opacity(0.12))).text_color(green(p)),
        }
        .child(text)
    }

    fn gh_pr_box(&self, state: &GhState, full: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(pr) = &state.pr else {
            let text = if on_default(state) { tr("On the default branch. Pull requests start from another branch.") } else { tr("No pull request for this branch") };
            // .ghp-prl.none: 36px min, padding 6px 10px 6px 12px, radius 10, soft bg, muted (styles.css:935-945)
            return div()
                .flex()
                .when(full, |d| d.items_start())
                .when(!full, |d| d.items_center().mt(px(4.)))
                .gap(px(8.))
                .w_full()
                .min_h(px(36.))
                .pl(px(12.))
                .pr(px(10.))
                .py(px(6.))
                .rounded(px(10.))
                .bg(p.soft)
                .text_color(p.muted)
                .child(stroke_icon(PR_ICON, 14.).when(full, |i| i.mt(px(3.))))
                .child(div().min_w_0().when(!full, |d| d.truncate()).line_height(gpui::relative(1.4)).child(text))
                .into_any_element();
        };
        let failing = pr.checks.iter().filter(|c| c.state == "fail").count();
        let shown = full || self.github.pr_open.unwrap_or(failing > 0);
        let elapsed = self.github.pr_motion
            .filter(|_| !full && !self.lite_mode() && !cx.reduce_motion())
            .map_or(f32::INFINITY, |at| at.elapsed().as_secs_f32() * 1000.);
        let turn = disclosure_turn(shown, elapsed);
        let (status, tone) = pr_status(pr);
        let title = if full {
            let url = pr.url.clone();
            div()
                .flex()
                .items_start()
                .gap(px(8.))
                .min_w_0()
                .child(stroke_icon(PR_ICON, 14.).text_color(p.muted).mt(px(3.)))
                .child(
                    div()
                        .id("gh-pr-title")
                        .flex_1()
                        .min_w_0()
                        .line_height(gpui::relative(1.4))
                        .text_color(p.ink)
                        .cursor_pointer()
                        .on_click(move |_, _, cx| cx.open_url(&url))
                        .child({
                            // `<b>title</b> <span class="n">#N</span>` wraps as one run of text.
                            let text = format!("{} #{}", pr.title, pr.number);
                            let cut = pr.title.len();
                            gpui::StyledText::new(text.clone()).with_highlights([
                                (0..cut, gpui::HighlightStyle { font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }),
                                (cut + 1..text.len(), gpui::HighlightStyle { color: Some(p.faint), ..Default::default() }),
                            ])
                        }),
                )
                .into_any_element()
        } else {
            div()
                .id("gh-pr-line")
                .role(Role::Button)
                .aria_expanded(shown)
                .focusable()
                .tab_stop(true)
                .flex()
                .when(shown, |d| d.items_start())
                .when(!shown, |d| d.items_center())
                .gap(px(8.))
                .w_full()
                .min_w_0()
                .min_h(px(36.))
                .pl(px(12.))
                .pr(px(10.))
                .py(px(6.))
                .rounded(px(10.))
                .text_color(p.ink)
                .cursor_pointer()
                .hover(|d| d.bg(p.soft))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.github.pr_open = Some(!shown);
                    app.github.pr_motion = Some(std::time::Instant::now());
                    cx.notify();
                }))
                .child(stroke_icon(PR_ICON, 14.).text_color(p.muted).when(shown, |i| i.mt(px(1.))))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .line_height(gpui::relative(1.4))
                        .when(!shown, |d| d.truncate())
                        .child(format!("#{} {}", pr.number, pr.title)),
                )
                .child(self.gh_chip(status, tone))
                .child(chevron(10., false).text_color(p.muted).rotate(gpui::percentage(turn * 0.5)))
                .children((elapsed < 160.).then(disclosure_frame))
                .into_any_element()
        };
        let fail: Vec<_> = pr.checks.iter().filter(|c| c.state == "fail").cloned().collect();
        let wait: Vec<_> = pr.checks.iter().filter(|c| c.state == "pending").cloned().collect();
        let total = pr.checks.len();
        let details = shown.then(|| {
            let url = pr.url.clone();
            let number = pr.number;
            let pr_url = pr.url.clone();
            let mut chips = vec![self.gh_chip(pr_state_name(&pr.state).into(), Tone::Plain)];
            if total > 0 {
                chips.push(if !fail.is_empty() {
                    self.gh_chip(trf("{current} of {total} checks failing", &[("current", &fail.len()), ("total", &total)]), Tone::Bad)
                } else if !wait.is_empty() {
                    self.gh_chip(trf("{current} of {total} checks running", &[("current", &wait.len()), ("total", &total)]), Tone::Plain)
                } else {
                    self.gh_chip(trf(if total == 1 { "All {n} check passed" } else { "All {n} checks passed" }, &[("n", &total)]), Tone::Ok)
                });
            }
            match pr.review.as_deref() {
                Some("approved") => chips.push(self.gh_chip(tr("Approved").into(), Tone::Ok)),
                Some("changes") => chips.push(self.gh_chip(tr("Changes requested").into(), Tone::Bad)),
                _ if pr.review_requests > 0 => chips.push(self.gh_chip(trf(
                    if pr.review_requests == 1 { "{n} review requested" } else { "{n} reviews requested" },
                    &[("n", &pr.review_requests)],
                ), Tone::Plain)),
                Some("required") => chips.push(self.gh_chip(tr("Review required").into(), Tone::Plain)),
                _ => {}
            }
            match pr.mergeable.as_str() {
                "conflict" => chips.push(self.gh_chip(tr("Conflicts").into(), Tone::Bad)),
                "yes" => chips.push(self.gh_chip(tr("No conflicts").into(), Tone::Ok)),
                _ => {}
            }
            // .ghp-prd: gap 8, padding 2px 12px 10px 34px; full: padding 0 (styles.css:947-950)
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .when(!full, |d| d.pt(px(2.)).pr(px(12.)).pb(px(10.)).pl(px(34.)))
                .when(elapsed < 180., |d| {
                    let amount = crate::dock::css_out(elapsed / 180.);
                    d.relative().top(px(-4. * (1. - amount))).opacity(amount).child(disclosure_frame())
                })
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(5.))
                        .children(chips)
                        .child(
                            div()
                                .id("gh-pr-ext")
                                .ml_auto()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .text_color(p.muted)
                                .text_size(self.text_scale.size(TypeRole::Meta))
                                .cursor_pointer()
                                .hover(|d| d.text_color(p.ink))
                                .child("GitHub")
                                .child(stroke_icon(EXT_ICON, 12.))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        ),
                )
                .when(!fail.is_empty() || !wait.is_empty(), |d| {
                    d.child(div().flex().flex_col().children(fail.iter().chain(&wait).enumerate().map(|(i, c)| {
                        let failed = c.state == "fail";
                        let prompt = format!("CI check \"{}\" failed on PR #{number} ({pr_url}). Read its log and fix it.", c.name);
                        // .ghp-checks li: 32px min, gap 8, fs-meta; dot 7px (styles.css:961-966)
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .min_h(px(32.))
                            .text_size(self.text_scale.size(TypeRole::Meta))
                            .child(div().flex_none().size(px(7.)).rounded_full().bg(if failed { p.red } else { tok(p, "--decor", p.faint) }))
                            .child(div().flex_1().min_w_0().truncate().text_color(p.ink).child(c.name.clone()))
                            .child(if failed {
                                self.gh_go(("gh-check-send", i), tr("Send to agent"), false)
                                    .tooltip(|window, cx| crate::theme::Tip::new(tr("Puts a prompt about this check in the message box")).build(window, cx))
                                    .on_click(cx.listener(move |app, _, window, cx| app.gh_draft(prompt.clone(), window, cx)))
                                    .into_any_element()
                            } else {
                                div().text_color(p.faint).child(tr("running")).into_any_element()
                            })
                    })))
                })
        });
        // .ghp-pr: radius 10, ring line; full: gap 10, padding 12 (styles.css:934, 949)
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .rounded(px(10.))
            .relative()
            .child(outline(p.line, 10.))
            .when(!full, |d| d.mt(px(4.)))
            .when(full, |d| d.gap(px(10.)).p(px(12.)))
            .child(title)
            .children(details)
            .into_any_element()
    }

    fn gh_lists(&self, state: &GhState, shown: GhKind, wide: bool, diffs: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.gh_session().unwrap_or_default().to_owned();
        let view = self.github.view(&session);
        let changes = match view.and_then(|v| v.lists.get(&GhKind::Changes)) {
            Some((GhList::Changes(ch), _)) => Some(ch),
            _ => None,
        };
        let kinds = Self::gh_kinds(state);
        let tabs_focus: Vec<_> = kinds.iter().map(|&kind| {
            self.github.tabs_focus.borrow_mut().entry(kind)
                .or_insert_with(|| cx.focus_handle()).clone().tab_stop(kind == shown)
        }).collect();
        let width = self.github.tabs_width.get();
        let narrow = width <= px(440.);
        let compact = width <= px(330.);
        let desktop = cx.weak_entity();
        // .ghp-tabs: 40px, padding 0 8px, gap 2, border-bottom (styles.css:968-975)
        let tabs = div()
            .id("gh-tabs")
            .role(Role::TabList)
            .aria_label(tr("Lists"))
            .relative()
            .flex_none()
            .flex()
            .gap(px(if compact { 0. } else { 2. }))
            .h(px(40.))
            .px(px(8.))
            .border_b_1()
            .border_color(p.line)
            .overflow_hidden()
            .child(gpui::canvas(
                move |bounds, window, cx| {
                    if bounds.size.width != width {
                        let desktop = desktop.clone();
                        window.defer(cx, move |_, cx| {
                            let _ = desktop.update(cx, |app, cx| {
                                app.github.tabs_width.set(bounds.size.width);
                                cx.notify();
                            });
                        });
                    }
                },
                |_, _, _, _| {},
            ).absolute().inset_0())
            .children(kinds.iter().enumerate().map(|(index, &k)| {
                let n = match k {
                    GhKind::Changes => changes.map_or(state.dirty, |c| c.files.len() as u64 + c.more_files),
                    GhKind::Prs => state.counts.prs,
                    GhKind::Issues => state.counts.issues,
                    GhKind::Branches => state.counts.branches,
                };
                let up = if k == GhKind::Changes { changes.map_or(state.ahead, |c| c.commits.len() as u64 + c.more_commits) } else { 0 };
                let selected = k == shown;
                let key_order = kinds.clone();
                let key_focus = tabs_focus.clone();
                let click_focus = tabs_focus[index].clone();
                div()
                    .id(gpui::SharedString::from(format!("gh-tab-{}", list_name(k))))
                    .role(Role::Tab)
                    .aria_selected(selected)
                    .aria_label(format!("{}, {n}{}", list_name(k), if up > 0 {
                        trf(", {commits} to push", &[("commits", &plural(up, "commit"))])
                    } else { String::new() }))
                    .track_focus(&tabs_focus[index])
                    .focus_visible(|tab| tab.rounded(px(8.)).bg(p.soft))
                    .relative()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(8.))
                    .cursor_pointer()
                    .text_color(if selected { p.ink } else { p.muted })
                    .hover(|d| d.text_color(p.ink))
                    .child(if narrow && k == GhKind::Prs { tr("PRs") } else { list_name(k) })
                    .when(!compact || selected || index == 0, |tab| tab.child(
                        div()
                            .flex()
                            .text_size(meta)
                            .text_color(p.faint)
                            .child(num(n))
                            .when(up > 0, |d| d.child(div().text_color(p.muted).child(format!(" ↑{up}")))),
                    ))
                    .when(selected, |d| {
                        d.child(div().absolute().left(px(8.)).right(px(8.)).bottom(px(-1.)).h(px(2.)).rounded_t(px(2.)).bg(p.ink))
                    })
                    .on_click(cx.listener(move |app, _, window, cx| {
                        click_focus.focus(window, cx);
                        app.gh_select_list(k, cx);
                    }))
                    .on_key_down(cx.listener(move |app, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.modifiers.modified() { return; }
                        let len = key_order.len();
                        let next = match event.keystroke.key.as_str() {
                            "left" => (index + len - 1) % len,
                            "right" => (index + 1) % len,
                            "home" => 0,
                            "end" => len - 1,
                            _ => return,
                        };
                        app.gh_select_list(key_order[next], cx);
                        key_focus[next].focus(window, cx);
                        window.prevent_default();
                        cx.stop_propagation();
                    }))
            }));
        let body = if shown == GhKind::Changes {
            self.gh_changes_view(state, wide, diffs, cx)
        } else {
            div()
                .id("gh-list")
                .role(Role::TabPanel)
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(8.))
                .pt(px(if wide { 8. } else { 4. }))
                .pb(px(if wide { 24. } else { 16. }))
                .child(self.gh_list_body(view, shown, state.busy, cx))
                .into_any_element()
        };
        div().flex().flex_col().flex_1().min_h_0().child(tabs).child(body).into_any_element()
    }

    fn gh_list_body(&self, view: Option<&GhView>, kind: GhKind, busy: bool, cx: &Context<Self>) -> AnyElement {
        let read_only = self.store.selected_view_root().is_some();
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let Some((list, _)) = view.and_then(|v| v.lists.get(&kind)) else {
            return self.gh_wait(match kind {
                GhKind::Changes => tr("Loading changes…"),
                GhKind::Prs => tr("Loading pull requests…"),
                GhKind::Issues => tr("Loading issues…"),
                GhKind::Branches => tr("Loading branches…"),
            }).px(px(16.)).into_any_element();
        };
        let act = view.and_then(|v| v.act.clone());
        let running = act.as_ref().is_some_and(|a| !a.done);
        let busy_on = |src: &str| act.as_ref().filter(|a| !a.done && a.src == src).map(|a| running_label(a.kind));
        let empty = |t: &str| div().p(px(8.)).text_color(p.muted).text_size(meta).child(t.to_owned()).into_any_element();
        // .ghp-row: padding 8, gap 10; icon muted, top 3 (styles.css:983-987)
        let row = |icon: AnyElement, title: AnyElement, sub: String, tail: AnyElement| {
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .min_w_0()
                .p(px(8.))
                .child(div().flex_none().self_start().mt(px(3.)).text_color(p.muted).child(icon))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(title)
                        .child(div().truncate().text_color(p.faint).text_size(meta).child(sub)),
                )
                .child(tail)
        };
        let link_title = |id: gpui::SharedString, title: String, url: String| {
            div()
                .id(id)
                .text_color(p.ink)
                .line_height(gpui::relative(1.4))
                .line_clamp(2)
                .cursor_pointer()
                .hover(|d| d.underline())
                .child(title)
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
        };
        match list {
            GhList::Error(error) => div()
                .m(px(8.))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(10.))
                .px(px(12.))
                .py(px(10.))
                .rounded(px(10.))
                .bg(tok(p, "--redT", p.red.opacity(0.12)))
                .child(div().min_w_0().text_color(tok(p, "--coralD", p.red)).child(error.clone()))
                .child(self.gh_go("gh-retry-list", tr("Try again"), false).on_click(cx.listener(move |app, _, _, _| app.gh_reload(Some(kind)))))
                .into_any_element(),
            GhList::Prs(items) if items.is_empty() => empty(tr("No open pull requests.")),
            GhList::Issues(items) if items.is_empty() => empty(tr("No open issues.")),
            GhList::Branches(items) if items.is_empty() => empty(tr("No local branches.")),
            GhList::Changes(_) => div().into_any_element(),
            GhList::Prs(items) => div()
                .flex()
                .flex_col()
                .children(items.iter().map(|pr: &GhPrItem| {
                    let review = match pr.review.as_deref() {
                        Some("requested") => Some(tr("review requested")),
                        Some("approved") => Some("approved"),
                        Some("changes") => Some(tr("changes requested")),
                        _ => None,
                    };
                    let checks = match pr.checks.as_deref() {
                        Some("fail") => Some(tr("checks failing")),
                        Some("pending") => Some(tr("checks running")),
                        _ => None,
                    };
                    let sub = [Some(format!("#{}", pr.number)), Some(pr.branch.clone()), Some(if pr.mine { tr("you").into() } else { pr.author.clone() }), pr.draft.then(|| tr("draft").into()), checks.map(Into::into), review.map(Into::into)]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<String>>()
                        .join(" · ");
                    let src = format!("pr:{}", pr.number);
                    let number = pr.number;
                    let branch = pr.branch.clone();
                    let tail = if pr.current {
                        self.gh_tag(tr("this branch"), false, None)
                    } else if read_only {
                        div().into_any_element()
                    } else {
                        self.gh_row_acts(
                            &src,
                            busy_on(&src),
                            running,
                            (tr("New session"), None, GhAction::OpenPr { number }, None),
                            vec![(tr("Check out here…"), tr("Switches this session's folder to the PR").to_owned(), busy.then_some(BUSY_WHY), GhAction::CheckoutPr { number }, Some(branch))],
                            cx,
                        )
                    };
                    div()
                        .child(row(stroke_icon(PR_ICON, 14.).into_any_element(), link_title(format!("gh-pr-{number}").into(), pr.title.clone(), pr.url.clone()), sub, tail))
                        .children(self.gh_act_result(act.as_ref(), &[src.as_str()], cx).map(|r| div().ml(px(26.)).mb(px(6.)).child(r)))
                }))
                .into_any_element(),
            GhList::Issues(items) => div()
                .flex()
                .flex_col()
                .children(items.iter().map(|i: &GhIssueItem| {
                    let sub = [
                        Some(format!("#{}", i.number)),
                        (!i.labels.is_empty()).then(|| i.labels.join(", ")),
                        i.assigned_to_me.then(|| tr("assigned to you").into()),
                        (i.comments > 0).then(|| plural(i.comments, "comment")),
                        Some(trf("updated {when}", &[("when", &ago_iso(&i.updated_at))])),
                    ]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<String>>()
                    .join(" · ");
                    let prompt = format!("Work on issue #{}: {} ({})", i.number, i.title, i.url);
                    let tail = self
                        .gh_go(("gh-issue-work", i.number as usize), tr("Work on it"), false)
                        .tooltip(|window, cx| crate::theme::Tip::new(tr("Puts a prompt about this issue in the message box")).build(window, cx))
                        .on_click(cx.listener(move |app, _, window, cx| app.gh_draft(prompt.clone(), window, cx)))
                        .into_any_element();
                    row(stroke_icon(ISSUE_ICON, 14.).into_any_element(), link_title(format!("gh-issue-{}", i.number).into(), i.title.clone(), i.url.clone()), sub, tail)
                }))
                .into_any_element(),
            GhList::Branches(items) => div()
                .flex()
                .flex_col()
                .children(items.iter().map(|b: &GhBranchItem| {
                    let sub = [b.is_default.then(|| tr("default").to_owned()), b.updated_at.as_deref().map(ago_iso)].into_iter().flatten().collect::<Vec<_>>().join(" · ");
                    let src = format!("br:{}", b.name);
                    let name = b.name.clone();
                    // git refuses to switch to, open or delete a branch checked out in any folder, so these rows only say where.
                    let tail = if b.current {
                        self.gh_tag(tr("current"), false, Some(tr("Checked out in this session's folder, so it cannot be switched to, opened in a new session or deleted").into()))
                    } else if let Some(tree) = &b.worktree {
                        let home = &self.store.home;
                        let tree = if !home.is_empty() && tree.starts_with(home.as_str()) { format!("~{}", &tree[home.len()..]) } else { tree.clone() };
                        self.gh_tag(tr("in worktree"), true, Some(trf("Open in {path}. Checked out there, so it cannot be switched to, opened in a new session or deleted here", &[("path", &tree)])))
                    } else if read_only {
                        div().into_any_element()
                    } else {
                        self.gh_row_acts(
                            &src,
                            busy_on(&src),
                            running,
                            (tr("Switch"), busy.then_some(BUSY_WHY), GhAction::Checkout { branch: name.clone() }, Some(trf("Switch to {branch}", &[("branch", &name)]))),
                            vec![
                                (tr("Open in a new session…"), tr("In its own folder; this session's folder stays").to_owned(), None, GhAction::OpenBranch { branch: name.clone() }, None),
                                (tr("Delete branch…"), tr("Local branch only; GitHub's copy stays").to_owned(), b.is_default.then_some(tr("Not available for the default branch")), GhAction::DeleteBranch { branch: name.clone() }, None),
                            ],
                            cx,
                        )
                    };
                    let title = div().truncate().font_family(CODE_FONT).text_color(p.ink).line_height(gpui::relative(1.4)).child(b.name.clone()).into_any_element();
                    div()
                        .child(row(stroke_icon(BRANCH_ICON, 14.).into_any_element(), title, sub, tail))
                        .children(self.gh_act_result(act.as_ref(), &[src.as_str()], cx).map(|r| div().ml(px(26.)).mb(px(6.)).child(r)))
                }))
                .into_any_element(),
        }
    }

    fn gh_tag(&self, text: &str, off: bool, tip: Option<String>) -> AnyElement {
        // .ghp-tag: 20px, padding 0 7px, pill, ring line2, fs-caption (styles.css:923-924)
        let p = self.palette;
        div()
            .id(gpui::SharedString::from(format!("gh-tag-{text}")))
            .flex_none()
            .flex()
            .items_center()
            .h(px(20.))
            .px(px(7.))
            .rounded_full()
            .relative()
            .child(outline(if off { p.line } else { p.line2 }, 10.))
            .text_color(if off { p.faint } else { p.muted })
            .text_size(self.text_scale.size(TypeRole::Caption))
            .whitespace_nowrap()
            .child(text.to_owned())
            .when_some(tip, |d, tip| d.tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx)))
            .into_any_element()
    }

    /// One visible action and a menu for the rest, joined as one control (.ghp-split: styles.css:902-906).
    #[allow(clippy::type_complexity)]
    fn gh_row_acts(
        &self,
        src: &str,
        busy: Option<&'static str>,
        running: bool,
        prim: (&'static str, Option<&'static str>, GhAction, Option<String>),
        items: Vec<(&'static str, String, Option<&'static str>, GhAction, Option<String>)>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = self.palette;
        let (label, off, action, tip) = prim;
        let disabled = running || off.is_some();
        let src_main = src.to_owned();
        let main = div()
            .id(gpui::SharedString::from(format!("gh-row-{src}")))
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(26.))
            .px(px(9.))
            .rounded_l(px(7.))
            .text_size(self.text_scale.size(TypeRole::Meta))
            .whitespace_nowrap()
            .text_color(if disabled { p.faint } else { p.ink })
            .when(!disabled, |d| d.cursor_pointer().hover(|d| d.bg(p.soft)))
            .when_some(busy, |d, b| d.child(self.rail_led("gh-row-led", crate::dock::led::LedPattern::Think)).child(format!("{b}…")))
            .when(busy.is_none(), |d| d.child(label))
            .when_some(off.map(str::to_owned).or(tip), |d, tip| d.tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx)))
            .when(!disabled, |d| d.on_click(cx.listener(move |app, _, window, cx| app.gh_run(src_main.clone(), action.clone(), None, window, cx))));
        let desktop = cx.entity().downgrade();
        let src_more = src.to_owned();
        let more = gpui_component::button::Button::new(gpui::SharedString::from(format!("gh-row-more-{src}")))
            .ghost()
            .w(px(22.))
            .h(px(26.))
            .rounded_r(px(7.))
            .rounded_l(px(0.))
            .border_l_1()
            .border_color(p.line2)
            .text_color(p.muted)
            .disabled(running)
            .p_0()
            .icon(chevron(10., false))
            .tooltip(tr("More actions"))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                menu = menu.min_w(px(300.));
                for (label, sub, off, action, pr_branch) in &items {
                    let (desktop, src, action, pr_branch) = (desktop.clone(), src_more.clone(), action.clone(), pr_branch.clone());
                    menu = menu.item(menu_item(label, off.map_or(sub.clone(), str::to_owned), off.is_some(), p).on_click(move |_, window, cx| {
                        let _ = desktop.update(cx, |app, cx| app.gh_run(src.clone(), action.clone(), pr_branch.clone(), window, cx));
                    }));
                }
                menu
            });
        div()
            .flex_none()
            .flex()
            .rounded(px(7.))
            .relative()
            .child(outline(if disabled && running { p.line } else { p.line2 }, 7.))
            .child(main)
            .child(more)
            .into_any_element()
    }
}

/// A two-line menu row: the action, then why or what (`.mi .nm2` + `small`: styles.css:307-318).
fn menu_item(label: &str, sub: String, off: bool, p: Palette) -> PopupMenuItem {
    let label = label.to_owned();
    PopupMenuItem::element(move |_, _| {
        div()
            .flex()
            .flex_col()
            .py(px(1.))
            .child(div().text_color(if off { p.faint } else { p.ink }).child(label.clone()))
            .child(div().text_size(px(13.)).line_height(gpui::relative(1.3)).text_color(p.muted).child(sub.clone()))
    })
    .disabled(off)
}
