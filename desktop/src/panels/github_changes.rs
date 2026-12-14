//! The GitHub pane's Changes tree and its full-screen diff column (main's GitHubPane.tsx ChangesView, ChangeTree, DiffPane).

use crate::i18n::{tr, trf};
use super::github::{Mode, Picked, ago_iso, coral_t, chevron, disclosure_frame, disclosure_turn, green, no_git, num, outline, plural, ring, stroke_icon, tok};
use crate::{
    protocol::gh::{GhChanges, GhCommit, GhDiffSpec, GhFileChange, GhKind, GhList, GhState},
    shell::Desktop,
    theme::{CODE_FONT, TypeRole},
};
use gpui::{
    AnyElement, ClipboardItem, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, Role,
    StatefulInteractiveElement, Styled, div, img, prelude::FluentBuilder, px,
};
use gpui_component::diff::{Diff, DiffDecoration, DiffHunkSeparator, DiffLineRange, DiffSide};
use std::collections::BTreeMap;

/// Rows a list draws at most; the server already caps changes at 300.
const ROWS_MAX: usize = 300;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NodeKind {
    Sec,
    Dir,
    File,
    Commit,
    More,
}

#[derive(Clone)]
struct Node {
    k: String,
    kind: NodeKind,
    label: String,
    count: Option<u64>,
    extra: Option<String>,
    note: Option<String>,
    file: Option<(GhFileChange, GhDiffSpec, String)>,
    commit: Option<GhCommit>,
    kids: Vec<Node>,
}

struct Row<'a> {
    node: &'a Node,
    depth: usize,
    open: Option<bool>,
}

// The web's lastIndexOf('/', length - 2): a trailing slash (a new folder row) stays on the base name.
fn last_cut(p: &str) -> Option<usize> {
    p.strip_suffix('/').unwrap_or(p).rfind('/')
}
fn base_of(p: &str) -> &str {
    last_cut(p).map_or(p, |c| &p[c + 1..])
}
fn dir_of(p: &str) -> &str {
    last_cut(p).map_or("", |c| &p[..c])
}
fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}

fn node(k: String, kind: NodeKind, label: String) -> Node {
    Node { k, kind, label, count: None, extra: None, note: None, file: None, commit: None, kids: Vec::new() }
}

fn leaf(pre: &str, f: &GhFileChange, spec: GhDiffSpec, place: &str) -> Node {
    let mut n = node(format!("{pre}f:{}>{}", f.old_path.as_deref().unwrap_or(""), f.path), NodeKind::File, base_of(&f.path).to_owned());
    n.file = Some((f.clone(), spec, place.to_owned()));
    n
}

#[derive(Default)]
struct Dir<'a> {
    dirs: BTreeMap<String, Dir<'a>>,
    files: Vec<&'a GhFileChange>,
    count: u64,
}

fn file_nodes(pre: &str, files: &[GhFileChange], mode: Mode, spec: &dyn Fn(&GhFileChange) -> GhDiffSpec, place: &str) -> Vec<Node> {
    if mode == Mode::List {
        return files.iter().map(|f| leaf(pre, f, spec(f), place)).collect();
    }
    let mut top = Dir::default();
    for f in files {
        let segs: Vec<&str> = f.path.trim_end_matches('/').split('/').collect();
        let mut d = &mut top;
        d.count += 1;
        for s in &segs[..segs.len() - 1] {
            d = d.dirs.entry((*s).to_owned()).or_default();
            d.count += 1;
        }
        d.files.push(f);
    }
    fn walk(d: &Dir, path: &str, pre: &str, spec: &dyn Fn(&GhFileChange) -> GhDiffSpec, place: &str) -> Vec<Node> {
        let mut out = Vec::new();
        for (first, n0) in &d.dirs {
            // A folder whose only child is a folder folds into one row (apps/api).
            let mut name = first.clone();
            let mut n = n0;
            while n.files.is_empty() && n.dirs.len() == 1 {
                let (child, cd) = n.dirs.iter().next().expect("one child");
                name = format!("{name}/{child}");
                n = cd;
            }
            let p = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
            let mut dir = node(format!("{pre}d:{p}"), NodeKind::Dir, name);
            dir.count = Some(n.count);
            dir.extra = Some(p.clone());
            dir.kids = walk(n, &p, pre, spec, place);
            out.push(dir);
        }
        let mut files = d.files.clone();
        files.sort_by(|a, b| a.path.cmp(&b.path));
        out.extend(files.into_iter().map(|f| leaf(pre, f, spec(f), place)));
        out
    }
    walk(&top, "", pre, spec, place)
}

fn more_row(pre: &str, n: u64, what: &str) -> Option<Node> {
    (n > 0).then(|| {
        let key = match what {
            "files" => "+{n} more files",
            "commits" => "+{n} more commits",
            _ => "+{n} more changed files not listed",
        };
        node(format!("{pre}more"), NodeKind::More, trf(key, &[("n", &num(n))]))
    })
}

fn change_nodes(ch: &GhChanges, mode: Mode) -> Vec<Node> {
    let files = &ch.files[..ch.files.len().min(ROWS_MAX)];
    let staged: Vec<GhFileChange> = files.iter().filter(|f| f.staged).cloned().collect();
    let work: Vec<GhFileChange> = files.iter().filter(|f| !f.staged).cloned().collect();
    let more = ch.more_files + ch.files.len().saturating_sub(ROWS_MAX) as u64;
    let mut out = Vec::new();
    if !staged.is_empty() {
        let mut sec = node("s:".into(), NodeKind::Sec, tr("Staged").into());
        sec.count = Some(staged.len() as u64);
        sec.kids = file_nodes("s:", &staged, mode, &|f| GhDiffSpec { side: "staged".into(), sha: None, path: f.path.clone(), old_path: f.old_path.clone() }, tr("Staged"));
        out.push(sec);
    }
    if !work.is_empty() || staged.is_empty() {
        let mut sec = node("w:".into(), NodeKind::Sec, tr("Changes").into());
        sec.count = Some(work.len() as u64);
        sec.note = (work.is_empty() && more == 0).then(|| tr("Nothing to commit").into());
        sec.kids = file_nodes(
            "w:",
            &work,
            mode,
            &|f| GhDiffSpec { side: if f.status == "untracked" { "untracked" } else { "work" }.into(), sha: None, path: f.path.clone(), old_path: None },
            tr("Not staged"),
        );
        out.push(sec);
    }
    // The server lists the first 300 files and does not say which group the rest belong to.
    out.extend(more_row("x:", more, "changed files not listed"));
    let commits = &ch.commits[..ch.commits.len().min(ROWS_MAX)];
    let more_commits = ch.more_commits + ch.commits.len().saturating_sub(ROWS_MAX) as u64;
    let mut sec = node("c:".into(), NodeKind::Sec, tr("Committed, not pushed").into());
    sec.count = Some(commits.len() as u64 + more_commits);
    sec.extra = ch.base.as_ref().map(|b| trf("vs {base}", &[("base", &b)]));
    sec.note = if ch.base.is_none() {
        Some(tr("No remote branch to compare with").into())
    } else if commits.is_empty() {
        Some(tr("Nothing to push").into())
    } else {
        None
    };
    for c in commits {
        let pre = format!("c:{}:", c.sha);
        let place = trf("Commit {sha}", &[("sha", &short_sha(&c.sha))]);
        let cf = &c.files[..c.files.len().min(ROWS_MAX)];
        let sha = c.sha.clone();
        let mut row = node(pre.clone(), NodeKind::Commit, c.subject.clone());
        row.count = Some(c.files.len() as u64 + c.more_files);
        row.commit = Some(c.clone());
        row.kids = file_nodes(&pre, cf, mode, &|f| GhDiffSpec { side: "commit".into(), sha: Some(sha.clone()), path: f.path.clone(), old_path: f.old_path.clone() }, &place);
        row.kids.extend(more_row(&pre, c.more_files + c.files.len().saturating_sub(ROWS_MAX) as u64, "files"));
        sec.kids.push(row);
    }
    sec.kids.extend(more_row("c:", more_commits, "commits"));
    out.push(sec);
    out
}

/// Sections and folders start open, commits closed; toggled holds the keys flipped from that.
fn rows_of<'a>(nodes: &'a [Node], toggled: &std::collections::HashSet<String>) -> Vec<Row<'a>> {
    fn go<'a>(list: &'a [Node], depth: usize, toggled: &std::collections::HashSet<String>, rows: &mut Vec<Row<'a>>) {
        for n in list {
            let first = matches!(n.kind, NodeKind::Sec | NodeKind::Dir);
            let open = (!n.kids.is_empty()).then(|| first != toggled.contains(&n.k));
            rows.push(Row { node: n, depth, open });
            if open == Some(true) {
                go(&n.kids, depth + 1, toggled, rows);
            }
        }
    }
    let mut rows = Vec::new();
    go(nodes, 0, toggled, &mut rows);
    rows
}

fn status_letter(status: &str) -> (&'static str, &'static str) {
    match status {
        "added" => ("A", tr("Added")),
        "deleted" => ("D", tr("Deleted")),
        "renamed" => ("R", tr("Renamed")),
        "untracked" => ("U", tr("Untracked")),
        "conflict" => ("!", tr("Conflict")),
        _ => ("M", tr("Modified")),
    }
}

impl Desktop {
    pub(super) fn gh_changes_view(&self, state: &GhState, wide: bool, diffs: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.gh_session().unwrap_or_default().to_owned();
        let list = self.github.view(&session).and_then(|v| v.lists.get(&GhKind::Changes)).map(|(l, _)| l);
        let ch = match list {
            Some(GhList::Changes(ch)) => Some(ch),
            _ => None,
        };
        let mode = self.github.mode;
        let summary = ch.map(|ch| {
            let (add, del) = ch.files.iter().fold((0, 0), |(a, d), f| (a + f.add.unwrap_or(0), d + f.del.unwrap_or(0)));
            let files = ch.files.len() as u64 + ch.more_files;
            if files == 0 {
                div().child(tr("Working tree clean")).into_any_element()
            } else {
                div()
                    .flex()
                    .child(trf(if files == 1 { "{n} file not committed" } else { "{n} files not committed" }, &[("n", &files)]))
                    .child(div().ml(px(8.)).flex().gap(px(6.)).child(div().text_color(green(p)).child(format!("+{}", num(add)))).child(div().text_color(p.red).child(format!("−{}", num(del)))))
                    .into_any_element()
            }
        });
        // .ghp-view: padding 2, gap 2, radius 8, soft; buttons 28x24 radius 6 (styles.css:998-1000)
        let toggle = |m: Mode, path: &'static str, tip: &'static str| {
            let on = mode == m;
            div()
                .id(if m == Mode::List { "gh-view-list" } else { "gh-view-tree" })
                .size(px(28.))
                .h(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |d| d.bg(p.surface).shadow(ring(p.line)))
                .hover(|d| d.text_color(p.ink))
                .tooltip(move |window, cx| crate::theme::Tip::new(tip).build(window, cx))
                .child(stroke_icon(path, 14.))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.github.mode = m;
                    cx.notify();
                }))
        };
        // .ghp-tb: 36px, padding 0 10px 0 16px, gap 8 (styles.css:992-993)
        let toolbar = div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(36.))
            .pl(px(16.))
            .pr(px(10.))
            .child(div().flex_1().min_w_0().truncate().text_color(p.muted).text_size(meta).children(summary))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .gap(px(2.))
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(p.soft)
                    .child(toggle(Mode::List, "M2.5 3.5h9M2.5 7h9M2.5 10.5h9", tr("Show as a list")))
                    .child(toggle(Mode::Tree, "M2.5 2.5h4M4.5 2.5v8h2.5M4.5 6.5h2.5M9 6.5h2.5M9 10.5h2.5", tr("Show as a folder tree"))),
            );
        let body = match list {
            None => self.gh_wait(tr("Loading changes…")).px(px(8.)).into_any_element(),
            Some(GhList::Error(error)) => div()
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
                .child(self.gh_go("gh-retry-changes", tr("Try again"), false).on_click(cx.listener(|app, _, _, _| app.gh_reload(Some(GhKind::Changes)))))
                .into_any_element(),
            Some(_) => ch.map(|ch| self.gh_tree(ch, state, diffs, cx)).unwrap_or_else(|| div().into_any_element()),
        };
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(toolbar)
            .child(
                // .ghp-list: padding 4px 8px 16px; wide 8px 8px 24px (styles.css:981, 1049)
                div()
                    .id("gh-changes")
                    .role(Role::TabPanel)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(8.))
                    .pt(px(if wide { 8. } else { 4. }))
                    .pb(px(if wide { 24. } else { 16. }))
                    .child(body),
            )
            .into_any_element()
    }

    /// `diffs`: the window fits the full-screen diff column, so a file click opens it.
    fn gh_tree(&self, ch: &GhChanges, state: &GhState, diffs: bool, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let caption = self.text_scale.size(TypeRole::Caption);
        let mode = self.github.mode;
        let nodes = change_nodes(ch, mode);
        let rows = rows_of(&nodes, &self.github.toggled);
        let motion = self.github.tree_motion.as_ref()
            .filter(|_| !self.lite_mode() && !cx.reduce_motion());
        let elapsed = motion.map_or(f32::INFINITY, |(_, at)| at.elapsed().as_secs_f32() * 1000.);
        let mut revealed: Option<(usize, usize)> = None;
        let session = self.gh_session().unwrap_or_default().to_owned();
        let picked = self.github.picked.as_ref().filter(|(id, _)| *id == session).map(|(_, pk)| pk.k.clone());
        let root = state.root.clone();
        let line2 = p.line2;
        let dark = !p.appearance.is_light();
        div()
            .id("gh-tree")
            .role(Role::Tree)
            .aria_label(tr("Changes"))
            .flex()
            .flex_col()
            .children(rows.into_iter().enumerate().map(|(i, r)| {
                let n = r.node;
                let d = r.depth as f32;
                let pad = 8. + d.min(1.) * 20. + (d - 1.).max(0.) * 14.;
                let k = n.k.clone();
                let open = r.open;
                let toggled = motion.is_some_and(|(key, _)| *key == k);
                let row_elapsed = if let Some((depth, start)) = revealed
                    && r.depth > depth
                {
                    elapsed - (i - start).min(2) as f32 * 25.
                } else {
                    revealed = (toggled && open == Some(true)).then_some((r.depth, i + 1));
                    f32::INFINITY
                };
                let cv = |on: Option<bool>| match on {
                    Some(open) => {
                        let turn = disclosure_turn(open, if toggled { elapsed } else { f32::INFINITY });
                        div().flex_none().w(px(12.)).text_color(p.muted)
                            .child(chevron(10., true).rotate(gpui::percentage(turn * 0.25)))
                            .into_any_element()
                    }
                    None => div().flex_none().w(px(12.)).into_any_element(),
                };
                let base = div()
                    .id(k.clone())
                    .role(Role::TreeItem)
                    .relative()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .min_h(px(28.))
                    .py(px(3.))
                    .pr(px(8.))
                    .pl(px(pad))
                    .rounded(px(7.))
                    .text_color(p.ink)
                    .line_height(px(20.))
                    .when(open.is_some(), |d| d.aria_expanded(open == Some(true)))
                    .when(row_elapsed < 180., |d| {
                        let amount = crate::dock::css_out((row_elapsed / 180.).max(0.));
                        d.top(px(-4. * (1. - amount))).opacity(amount)
                    })
                    .children((row_elapsed < 180. || toggled && elapsed < 160.).then(disclosure_frame))
                    // Indent guides: one 1px line per level past the first, 14px apart from 34px (styles.css:1004).
                    .children((1..r.depth).map(|level| div().absolute().top_0().bottom_0().left(px(34. + (level as f32 - 1.) * 14.)).w(px(1.)).bg(line2)));
                let toggle_click = {
                    let k = k.clone();
                    cx.listener(move |app, _, _, cx| {
                        if !app.github.toggled.remove(&k) {
                            app.github.toggled.insert(k.clone());
                        }
                        app.github.tree_motion = Some((k.clone(), std::time::Instant::now()));
                        cx.notify();
                    })
                };
                match n.kind {
                    NodeKind::Sec => base
                        .min_h(px(32.))
                        .when(i > 0, |d| d.mt(px(4.)))
                        .text_size(meta)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.muted)
                        .cursor_pointer()
                        .hover(|d| d.bg(p.soft))
                        .child(cv(open))
                        .child(div().flex_none().child(n.label.clone()))
                        .child(div().flex_1().min_w_0().truncate().font_weight(FontWeight::NORMAL).text_color(p.faint).children(n.note.clone().or(n.extra.clone())))
                        .children(n.count.filter(|c| *c > 0).map(|c| div().font_weight(FontWeight::NORMAL).text_color(p.faint).child(num(c))))
                        .on_click(toggle_click)
                        .into_any_element(),
                    NodeKind::Dir => {
                        let icon = super::file_icons::image(n.label.rsplit('/').next().unwrap_or(&n.label), true, open == Some(true), dark);
                        let tip = n.extra.clone().unwrap_or_default();
                        base.cursor_pointer()
                            .hover(|d| d.bg(p.soft))
                            .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                            .child(cv(open))
                            .child(div().flex_none().size(px(16.)).children(icon.map(|i| img(i).size_full())))
                            .child(div().flex_1().min_w_0().truncate().child(n.label.clone()))
                            .child(div().text_size(meta).text_color(p.faint).child(num(n.count.unwrap_or(0))))
                            .on_click(toggle_click)
                            .into_any_element()
                    }
                    NodeKind::Commit => {
                        let c = n.commit.as_ref().expect(tr("commit row"));
                        let sub = format!("{} · {} · {} · {}", short_sha(&c.sha), c.author, ago_iso(&c.at), plural(n.count.unwrap_or(0), "file"));
                        let tip = c.subject.clone();
                        base.py(px(5.))
                            .cursor_pointer()
                            .hover(|d| d.bg(p.soft))
                            .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                            .child(cv(open))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(div().truncate().child(c.subject.clone()))
                                    .child(div().truncate().text_size(meta).line_height(px(18.)).text_color(p.faint).child(sub)),
                            )
                            .on_click(toggle_click)
                            .into_any_element()
                    }
                    NodeKind::More => base.text_size(meta).text_color(p.faint).child(cv(None)).child(div().flex_1().min_w_0().truncate().child(n.label.clone())).into_any_element(),
                    NodeKind::File => {
                        let (f, spec, place) = n.file.clone().expect(tr("file row"));
                        let (letter, _) = status_letter(&f.status);
                        let folder = f.path.ends_with('/');
                        let deleted = f.status == "deleted";
                        let inert = !diffs && (deleted || folder);
                        let selected = diffs && self.panel_ui.expanded && picked.as_deref() == Some(k.as_str());
                        let verb = if diffs { tr("Show the changes in") } else if deleted { tr("Deleted:") } else if folder { tr("New folder:") } else { tr("Open") };
                        let tip = format!("{verb} {}{}", f.old_path.as_ref().map(|o| format!("{o} → ")).unwrap_or_default(), f.path);
                        let letter_color = match f.status.as_str() {
                            "added" | "untracked" => green(p),
                            "modified" => p.amber,
                            "deleted" | "conflict" => p.red,
                            _ => p.muted,
                        };
                        let icon = super::file_icons::image(base_of(&f.path).trim_end_matches('/'), folder, false, dark);
                        let dir = dir_of(&f.path).to_owned();
                        let miss = self.github.miss.as_deref() == Some(k.as_str());
                        let file_root = root.clone();
                        let key = k.clone();
                        base.when(selected, |d| d.bg(coral_t(p)))
                            .when(!inert, |d| d.cursor_pointer().hover(|d| d.bg(p.soft)))
                            .aria_selected(selected)
                            .tooltip(move |window, cx| crate::theme::Tip::new(tip.clone()).build(window, cx))
                            .when(mode == Mode::Tree, |d| d.child(cv(None)))
                            .child(div().flex_none().size(px(16.)).children(icon.map(|i| img(i).size_full())))
                            .child(
                                div()
                                    .flex()
                                    .items_baseline()
                                    .flex_1()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .whitespace_nowrap()
                                    .child(
                                        div()
                                            .flex_none()
                                            .max_w_full()
                                            .truncate()
                                            .when(deleted, |d| d.text_color(p.muted).line_through())
                                            .child(n.label.clone()),
                                    )
                                    .when(miss, |d| d.child(div().ml(px(6.)).truncate().text_size(meta).text_color(p.accent_text).child(tr("Not in this session\u{2019}s folder"))))
                                    .when(!miss && mode == Mode::List && (!dir.is_empty() || f.old_path.is_some()), |d| {
                                        d.child(
                                            div()
                                                .ml(px(6.))
                                                .min_w_0()
                                                .truncate()
                                                .text_size(meta)
                                                .text_color(p.muted)
                                                .child(dir.clone())
                                                .children(f.old_path.clone().map(|o| div().text_color(p.faint).child(format!(" ← {o}")))),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .gap(px(6.))
                                    .text_size(meta)
                                    .whitespace_nowrap()
                                    .children(f.add.map(|a| div().text_color(green(p)).child(format!("+{}", num(a)))))
                                    .children(f.del.map(|d| div().text_color(p.red).child(format!("−{}", num(d))))),
                            )
                            .child(
                                div()
                                    .flex_none()
                                    .w(px(14.))
                                    .text_size(caption)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_center()
                                    .text_color(letter_color)
                                    .child(letter),
                            )
                            .when(!inert, |d| {
                                d.on_click(cx.listener(move |app, _, window, cx| {
                                    if diffs {
                                        let session = app.gh_session().unwrap_or_default().to_owned();
                                        app.panel_ui.agent_search = None;
                                        app.panel_ui.expanded = true;
                                        app.github.picked = Some((session, Picked { k: key.clone(), f: f.clone(), spec: spec.clone(), place: place.clone() }));
                                        app.github_sync(cx);
                                        cx.notify();
                                        return;
                                    }
                                    let path = file_root.as_ref().map_or(f.path.clone(), |r| format!("{}/{}", r.trim_end_matches('/'), f.path));
                                    if app.open_file_view(&path, None, window, cx) {
                                        return;
                                    }
                                    app.github.miss = Some(key.clone());
                                    let k = key.clone();
                                    cx.spawn(async move |this, cx| {
                                        cx.background_executor().timer(std::time::Duration::from_millis(2400)).await;
                                        let _ = this.update(cx, |app, cx| {
                                            if app.github.miss.as_ref() == Some(&k) {
                                                app.github.miss = None;
                                                cx.notify();
                                            }
                                        });
                                    })
                                    .detach();
                                    cx.notify();
                                }))
                            })
                            .into_any_element()
                    }
                }
            }))
            .into_any_element()
    }

    /// Full screen's right column: the picked file's diff (DiffPane in GitHubPane.tsx).
    pub(super) fn gh_diff_column(&self, state: &GhState, cx: &Context<Self>) -> AnyElement {
        let p = self.palette;
        let meta = self.text_scale.size(TypeRole::Meta);
        let session = self.gh_session().unwrap_or_default().to_owned();
        let column = div().flex().flex_col().flex_1().min_w_0().min_h_0().child(self.gh_col_head(tr("Diff"), true));
        // A picked file that left the list (staged, committed, another branch) leaves the pane empty.
        let picked = self.github.picked.as_ref().filter(|(id, _)| *id == session).map(|(_, pk)| pk.clone()).filter(|pk| {
            match self.github.view(&session).and_then(|v| v.lists.get(&GhKind::Changes)) {
                Some((GhList::Changes(ch), _)) => {
                    let files = match pk.spec.side.as_str() {
                        "commit" => ch.commits.iter().find(|c| Some(&c.sha) == pk.spec.sha.as_ref()).map(|c| c.files.as_slice()).unwrap_or(&[]),
                        _ => ch.files.as_slice(),
                    };
                    files.iter().any(|f| f.path == pk.spec.path && (pk.spec.side == "commit" || f.staged == (pk.spec.side == "staged")))
                }
                _ => true,
            }
        });
        let Some(pk) = picked.filter(|_| !no_git(state)) else {
            return column
                .child(div().flex_1().flex().items_center().justify_center().text_color(p.muted).child(tr("Select a file to see its changes")))
                .into_any_element();
        };
        let key = pk.spec.key();
        let entry = self.github.view(&session).and_then(|v| v.diffs.get(&key));
        let f = &pk.f;
        let add = f.add.or(entry.and_then(|e| e.diff.as_ref()).map(|d| d.add as u64));
        let rm = f.del.or(entry.and_then(|e| e.diff.as_ref()).map(|d| d.rm as u64));
        let icon = super::file_icons::image(base_of(&f.path).trim_end_matches('/'), f.path.ends_with('/'), false, !p.appearance.is_light());
        let split = !self.panel_ui.diff_unified;
        let path = f.path.clone();
        let open_path = state.root.as_ref().map_or(f.path.clone(), |r| format!("{}/{}", r.trim_end_matches('/'), f.path));
        let seg = |label: &'static str, on: bool, unified: bool| {
            div()
                .id(label)
                .h(px(26.))
                .px(px(11.))
                .flex()
                .items_center()
                .rounded(px(7.))
                .text_size(meta)
                .cursor_pointer()
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |d| d.bg(p.surface).shadow(ring(p.line)))
                .hover(|d| d.text_color(p.ink))
                .child(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.panel_ui.diff_unified = unified;
                    app.github_sync(cx);
                    cx.notify();
                }))
        };
        // .dv-head + .ghp-dvh: padding 10px 16px, gap 8, wraps, border-bottom (styles.css:2730, 1053-1059)
        let header = div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.))
            .px(px(16.))
            .py(px(10.))
            .border_b_1()
            .border_color(p.line)
            .child(div().flex_none().size(px(16.)).children(icon.map(|i| img(i).size_full())))
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap(px(10.))
                    .min_w_0()
                    .overflow_hidden()
                    .font_family(CODE_FONT)
                    .child(div().flex_none().font_weight(FontWeight::MEDIUM).text_color(p.ink).child(base_of(&f.path).to_owned()))
                    .child(div().min_w_0().truncate().text_size(meta).text_color(p.muted).child(dir_of(&f.path).to_owned())),
            )
            .child(
                div()
                    .id("gh-copy-path")
                    .flex_none()
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.))
                    .text_color(p.muted)
                    .cursor_pointer()
                    .hover(|d| d.bg(p.soft))
                    .tooltip(|window, cx| crate::theme::Tip::new(tr("Copy path")).build(window, cx))
                    .child(stroke_icon("M4.5 4.5V2.8c0-.4.3-.8.8-.8h5.9c.4 0 .8.3.8.8v5.9c0 .4-.3.8-.8.8H9.5M2.8 4.5h5.9c.4 0 .8.3.8.8v5.9c0 .4-.3.8-.8.8H2.8c-.4 0-.8-.3-.8-.8V5.3c0-.4.3-.8.8-.8z", 14.))
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(path.clone()))),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(7.))
                    .rounded_full()
                    .bg(tok(p, "--greenT", green(p).opacity(0.12)))
                    .text_color(green(p))
                    .text_size(self.text_scale.size(TypeRole::Caption))
                    .child(pk.place.clone()),
            )
            .when(add.is_some() || rm.is_some(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(px(5.))
                        .font_family(CODE_FONT)
                        .child(div().text_color(green(p)).child(format!("+{}", num(add.unwrap_or(0)))))
                        .child(div().text_color(p.red).child(format!("−{}", num(rm.unwrap_or(0))))),
                )
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .ml_auto()
                    .when(f.status != "deleted" && pk.spec.side != "commit", |d| {
                        d.child(
                            div()
                                .id("gh-open-file")
                                .h(px(28.))
                                .px(px(11.))
                                .flex()
                                .items_center()
                                .rounded(px(8.))
                                .text_size(meta)
                                .text_color(p.muted)
                                .relative()
                                .child(outline(p.line, 8.))
                                .cursor_pointer()
                                .hover(|d| d.bg(p.soft).text_color(p.ink))
                                .child(tr("Open file"))
                                .on_click(cx.listener(move |app, _, window, cx| {
                                    app.open_file_view(&open_path, None, window, cx);
                                })),
                        )
                    })
                    .child(div().flex().p(px(2.)).rounded(px(9.)).bg(p.soft).child(seg(tr("Split"), split, false)).child(seg(tr("Unified"), !split, true))),
            );
        let body = match entry {
            None => {
                // Skeleton rows the height of a code line (.ghp-sk: styles.css:1063-1065).
                div()
                    .pt(px(4.))
                    .children([62, 48, 74, 30, 0, 56, 81, 44, 67, 22, 0, 52, 70, 38].into_iter().map(|w| {
                        div().h(px(22.)).flex().items_center().pl(px(96.)).child(div().h(px(9.)).w(gpui::relative(w as f32 / 100.)).rounded(px(4.)).bg(p.soft))
                    }))
                    .into_any_element()
            }
            Some(e) if e.error.is_some() => div().p(px(20.)).text_color(p.muted).child(e.error.clone().unwrap_or_default()).into_any_element(),
            Some(e) if e.diff.is_none() => div().p(px(20.)).text_color(p.muted).child(tr("No diff for this file")).into_any_element(),
            // DiffViewer.tsx:419: a binary or skipped file shows its note instead of lines.
            Some(e) if e.diff.as_ref().is_some_and(|d| d.note.is_some()) => {
                div().p(px(20.)).text_color(p.muted).child(e.diff.as_ref().and_then(|d| d.note.clone()).unwrap_or_default()).into_any_element()
            }
            Some(_) => match &self.github.diff {
                Some(col) if col.shown.as_ref().is_some_and(|(k, _)| *k == key) => {
                    div()
                        .flex_1()
                        .min_h_0()
                        .child(
                            Diff::new(&col.state)
                                .size_full()
                                .header_visible(false)
                                .soft_wrap(true)
                                .syntax_highlight(col.syntax)
                                .hunk_separator(DiffHunkSeparator::Simple)
                                .change_background(false)
                                .decorations(col.changed.iter().map(|(side, line)| {
                                    let token = if *side == DiffSide::Original { "--diff-rm" } else { "--diff-add" };
                                    DiffDecoration::new(DiffLineRange::new("patch-file", *side, *line, *line)).with_background(tok(p, token, p.soft))
                                })),
                        )
                        .into_any_element()
                }
                _ => div().into_any_element(),
            },
        };
        column
            .child(div().flex().flex_col().flex_1().min_h_0().child(header).child(div().flex().flex_col().flex_1().min_h_0().child(body)))
            .into_any_element()
    }
}
