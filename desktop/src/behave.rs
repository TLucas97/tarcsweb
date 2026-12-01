//! Behavior suite runner (`TARCSWEB_BEHAVE=<scenario id|all>`), a development harness kept outside this repository.
//! Real input, element lookup and captures go through the helper its driver script provides.

use super::Desktop;
use crate::{panels::PanelId, protocol::ClientMessage, state::Store};
use gpui::{AsyncWindowContext, WeakEntity, Window, px, size};
use gpui_component::WindowExt as _;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

type Result<T = ()> = std::result::Result<T, String>;

// Scratch sessions the harness may drive, local to each machine.
const SCRATCH: [&str; 0] = [];
const READS: &[&str] = &[
    "hello", "ping", "peek", "list-past", "find-dirs", "search", "run-watch", "run-log",
    "run-full-log", "mcp-status", "history-load", "history-find", "changes-index", "changes-load",
    "changes-context", "agent-load", "tool-output-load", "context-load", "agent-activity",
    "watch-load", "watch-subs", "replay-load", "tree-list", "tree-read", "tree-find",
    "mention-find", "mention-list", "settings-load", "call-voices-load", "terminal-hooks-load",
    "folder-menu-load", "skills-load", "quit-check", "connect-check", "codex-check",
    "codex-models", "claude-models", "opencode-check", "opencode-models", "desktop-install-status",
    "dev-urls", "list-dirs", "commander-log-read", "group-read", "codex-agent-fast",
];
const INTERACTIVE: &[&str] = &[
    "button", "push button", "toggle button", "entry", "password text", "page tab", "menu item",
    "radio menu item", "check menu item", "link", "check box", "radio button", "combo box",
    "slider", "spin button", "list item", "tree item",
];
const UNAVAILABLE: &str = "unavailable: ";

struct Guard {
    scenario: String,
    scratch_writes: bool,
    scratch_only: bool,
    resume: Option<String>,
    dropped: Vec<Value>,
    // Answer writes that went through to a scratch session, kept whole so a report shows what reached the server.
    sent: Vec<Value>,
    panics: Vec<String>,
}

fn scratch_directory() -> Option<PathBuf> {
    std::env::var_os("TARCSWEB_BEHAVE_SCRATCH_DIR").map(PathBuf::from)
}

static GUARD: OnceLock<Mutex<Guard>> = OnceLock::new();

fn guard() -> Option<std::sync::MutexGuard<'static, Guard>> {
    GUARD.get().map(|guard| guard.lock().unwrap_or_else(|error| error.into_inner()))
}

/// Drops every write in behave mode unless it targets a scratch session and scratch writes are on.
pub(crate) fn allows(message: &ClientMessage, store: &Store) -> bool {
    let Some(mut guard) = guard() else {
        return true;
    };
    let value = serde_json::to_value(message).unwrap_or(Value::Null);
    let kind = value["type"].as_str().unwrap_or_default().to_owned();
    if let ClientMessage::Resume { id, widget: None } = message
        && guard.resume.as_ref() == Some(id)
        && guard.scratch_writes
    {
        guard.resume = None;
        return true;
    }
    if kind == "hello" && let Some(id) = value["sessionId"].as_str() {
        if id.starts_with("behave-dock-") {
            return false;
        }
    }
    if guard.scratch_only && READS.contains(&kind.as_str())
        && let Some(id) = value["sessionId"].as_str()
        && !store.roster.iter().any(|row| {
            row.id == id && scratch_directory().is_some_and(|root| root == std::path::Path::new(&row.cwd))
        })
    {
        return false;
    }
    if (kind == "commander-log-read" && guard.scenario == "dock.d2-commander")
        || (kind == "group-read" && value["sessionId"].as_str().is_some_and(|id| id.starts_with("behave-dock-")))
        || (kind == "changes-load" && value["id"] == "behave-panel-diff")
        || (kind == "changes-index" && guard.scenario == "panel.files-change-row")
        || (matches!(kind.as_str(), "run-log" | "run-full-log") && value["id"] == "behave-service")
    {
        return false;
    }
    if READS.contains(&kind.as_str()) {
        return true;
    }
    let writable_session = value["sessionId"].as_str();
    let resumed = match message {
        ClientMessage::Resume { id, .. } => Some(id.as_str()),
        _ => None,
    };
    let session = writable_session.or(resumed);
    let scratch = writable_session.is_some_and(|id| {
        store.roster.iter().any(|entry| entry.id == id && entry.cwd.ends_with("/gpui-scratch"))
    }) || resumed.is_some_and(|id| {
        store.past.iter().any(|entry| entry.id == id && entry.cwd.ends_with("/gpui-scratch"))
    });
    if guard.scratch_writes && !guard.scratch_only && scratch && writable_session.is_some() {
        if kind.ends_with("-answer") {
            let scenario = guard.scenario.clone();
            guard.sent.push(json!({ "scenario": scenario, "message": value }));
        }
        return true;
    }
    let scenario = guard.scenario.clone();
    guard.dropped.push(json!({ "scenario": scenario, "type": kind, "sessionId": session, "scratch": scratch }));
    eprintln!("behave: dropped a {kind} write");
    false
}

#[derive(Deserialize, Clone)]
struct Scenario {
    id: String,
    asserts: Vec<String>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    row: Option<String>,
    #[serde(default)]
    size: Option<String>,
    #[serde(default)]
    states: Vec<String>,
}

#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Locator {
    role: Option<String>,
    roles: Vec<String>,
    name: Option<String>,
    prefix: Option<String>,
    contains: Option<String>,
    within: Option<String>,
    state: Option<String>,
    union: bool,
    nth: usize,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct Entry {
    trigger: Option<Locator>,
    surface: Option<Locator>,
    open: String,
    key: Option<String>,
    text: Option<String>,
    via: Option<Locator>,
    state: Option<String>,
    other: Option<String>,
    rows: Vec<String>,
    avoid: Vec<String>,
    focus_by_tab: bool,
    focus_first: bool,
    wheel: Option<Locator>,
    pixels: bool,
    setup: Option<String>,
    parts: HashMap<String, Locator>,
    like: Option<String>,
    setup_chain: Vec<Locator>,
    open_check: Option<Locator>,
    deep: bool,
    lower: bool,
    auto_close_ms: Option<u64>,
    fixture: Option<String>,
    hover_at: Option<[f32; 2]>,
    steps: Vec<Step>,
    states: HashMap<String, CaptureState>,
    font_size: Option<CaptureFont>,
    row: Option<String>,
    probe: Option<String>,
    behavior: Option<BehaviorProbe>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct BehaviorProbe {
    steps: Vec<Step>,
    surface: Locator,
    trigger: Option<Locator>,
    toggle: Option<Locator>,
    other: Option<String>,
    rows: Vec<String>,
    avoid: Vec<String>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(default)]
struct CaptureState {
    steps: Vec<Step>,
    surface: Option<Locator>,
    shows: Option<Locator>,
    absent: Option<Locator>,
    focus: Option<Locator>,
    clipboard: Option<String>,
    check: Option<String>,
    primary: bool,
    font_size: Option<CaptureFont>,
    na: Option<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(untagged)]
enum CaptureFont {
    Fixed(f32),
    Theme(ThemeFont),
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ThemeFont {
    Caption,
    Meta,
    Ui,
    Body,
}

/// One action of a scripted scenario, with the effects it must have; each effect counts toward `check`.
#[derive(Deserialize, Clone, Default, Debug)]
#[serde(default)]
struct Step {
    act: String,
    on: Option<Locator>,
    to: Option<Locator>,
    at: Option<[f32; 2]>,
    to_at: Option<[f32; 2]>,
    key: Option<String>,
    text: Option<String>,
    notches: i32,
    ms: u64,
    check: Option<String>,
    shows: Option<Locator>,
    hides: Option<Locator>,
    focus: Option<Locator>,
    clipboard: Vec<String>,
    composer: Option<String>,
    find: Option<i64>,
    tag: Option<String>,
    no_tag: Option<String>,
    before: Option<Locator>,
    indent_from: Option<Locator>,
    tab_count: Option<usize>,
    request: Option<String>,
}

pub struct Config {
    scenarios: Vec<Scenario>,
    map: HashMap<String, Entry>,
    run: String,
    out: PathBuf,
    driver: PathBuf,
}

impl Config {
    pub fn from_env() -> Result<Option<Self>> {
        let Ok(selected) = std::env::var("TARCSWEB_BEHAVE") else {
            return Ok(None);
        };
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        let read = |name: &str| {
            fs::read_to_string(root.join("behave").join(name)).map_err(|error| format!("{name}: {error}"))
        };
        let all: Vec<Scenario> = serde_json::from_str(&read("scenarios.json")?).map_err(|e| e.to_string())?;
        let map: HashMap<String, Entry> = serde_json::from_str(&read("native-map.json")?).map_err(|e| e.to_string())?;
        let wanted: Vec<&str> = selected.split(',').map(str::trim).collect();
        let scenarios: Vec<Scenario> = all
            .into_iter()
            .filter(|scenario| selected == "all" || wanted.contains(&scenario.id.as_str()))
            .collect();
        if scenarios.is_empty() {
            return Err(format!("Unknown behave scenario: {selected}"));
        }
        let run = std::env::var("TARCSWEB_BEHAVE_RUN").unwrap_or_else(|_| "local".into());
        let out = std::env::var_os("TARCSWEB_BEHAVE_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("shots/behave").join(&run).join("native"));
        let driver = std::env::var_os("TARCSWEB_BEHAVE_DRIVER")
            .map(PathBuf::from)
            .ok_or("TARCSWEB_BEHAVE_DRIVER is missing")?;
        Ok(Some(Self { scenarios, map, run, out, driver }))
    }
}

#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
struct Rect {
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.width
    }
    fn bottom(&self) -> f32 {
        self.y + self.height
    }
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.right() && y >= self.y && y <= self.bottom()
    }
    fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2., self.y + self.height / 2.)
    }
    fn union(self, other: Rect) -> Rect {
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        Rect { x, y, width: self.right().max(other.right()) - x, height: self.bottom().max(other.bottom()) - y }
    }
}

#[derive(Deserialize, Clone)]
struct Node {
    role: String,
    name: String,
    states: Vec<String>,
    ext: Option<[f32; 4]>,
    parent: i64,
    #[serde(default)]
    path: String,
}

impl Node {
    fn rect(&self) -> Option<Rect> {
        let [x, y, width, height] = self.ext?;
        (width > 0. && height > 0.).then_some(Rect { x, y, width, height })
    }
    fn has(&self, state: &str) -> bool {
        self.states.iter().any(|s| s == state)
    }
    fn label(&self) -> String {
        format!("{} {:?}", self.role, self.name.chars().take(80).collect::<String>())
    }
}

struct Tree(Vec<Node>);

impl Tree {
    fn parent(&self, index: usize) -> Option<usize> {
        usize::try_from(self.0[index].parent).ok()
    }
    fn is_within(&self, index: usize, ancestor: usize) -> bool {
        let mut at = self.parent(index);
        while let Some(i) = at {
            if i == ancestor {
                return true;
            }
            at = self.parent(i);
        }
        false
    }
    fn matches(&self, index: usize, loc: &Locator) -> bool {
        let node = &self.0[index];
        loc.role.as_ref().is_none_or(|role| node.role == *role)
            && (loc.roles.is_empty() || loc.roles.contains(&node.role))
            && loc.name.as_ref().is_none_or(|name| node.name == *name)
            && loc.prefix.as_ref().is_none_or(|prefix| node.name.starts_with(prefix.as_str()))
            && loc.contains.as_ref().is_none_or(|part| node.name.contains(part.as_str()))
            && loc.state.as_ref().is_none_or(|state| node.has(state))
            && loc.within.as_ref().is_none_or(|within| {
                let mut at = self.parent(index);
                while let Some(i) = at {
                    if self.0[i].name.starts_with(within.as_str()) {
                        return true;
                    }
                    at = self.parent(i);
                }
                false
            })
    }
    fn find(&self, loc: &Locator) -> Option<usize> {
        (0..self.0.len()).filter(|&i| self.matches(i, loc) && self.0[i].ext.is_some()).nth(loc.nth)
    }
    fn descendants(&self, index: usize) -> Vec<usize> {
        (0..self.0.len()).filter(|&i| self.is_within(i, index)).collect()
    }
    fn rect_of(&self, index: usize, union: bool) -> Option<Rect> {
        if !union {
            return self.0[index].rect();
        }
        self.descendants(index)
            .into_iter()
            .filter_map(|i| self.0[i].rect())
            .reduce(Rect::union)
    }
    fn rect(&self, loc: &Locator) -> Option<Rect> {
        self.find(loc).and_then(|index| self.rect_of(index, loc.union))
    }
    fn hit(&self, x: f32, y: f32) -> Option<usize> {
        (0..self.0.len())
            .filter(|&i| self.0[i].rect().is_some_and(|r| r.contains(x, y)))
            .max_by_key(|&i| {
                let mut depth = 0;
                let mut at = self.parent(i);
                while let Some(p) = at {
                    depth += 1;
                    at = self.parent(p);
                }
                depth
            })
    }
    fn interactive(&self, index: usize) -> bool {
        let mut at = Some(index);
        while let Some(i) = at {
            if INTERACTIVE.contains(&self.0[i].role.as_str()) {
                return true;
            }
            at = self.parent(i);
        }
        false
    }
    fn focused(&self) -> Option<usize> {
        (0..self.0.len()).rev().find(|&i| self.0[i].has("focused"))
    }
}

#[derive(Serialize, Clone)]
struct Row {
    id: String,
    #[serde(rename = "assert")]
    check: String,
    result: &'static str,
    measured: Value,
    shot: Option<String>,
    note: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    attempts: Option<Vec<Row>>,
}

struct Driver {
    io: Arc<Mutex<(ChildStdin, BufReader<ChildStdout>)>>,
    child: Child,
}

impl Driver {
    fn spawn(path: &PathBuf) -> Result<Self> {
        let mut child = Command::new("python3")
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| format!("Could not start the behave driver: {error}"))?;
        let stdin = child.stdin.take().ok_or("driver stdin")?;
        let stdout = BufReader::new(child.stdout.take().ok_or("driver stdout")?);
        Ok(Self { io: Arc::new(Mutex::new((stdin, stdout))), child })
    }
}

impl Drop for Driver {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn start(config: Config, entity: WeakEntity<Desktop>, window: &Window, cx: &mut gpui::App) {
    let scratch_only = std::env::var("TARCSWEB_BEHAVE_SCRATCH_ONLY").as_deref() == Ok("1");
    if scratch_only {
        let _ = entity.update(cx, |app, cx| {
            app.start_visible = true;
            app.open_on_connect = None;
            cx.notify();
        });
    }
    let _ = GUARD.set(Mutex::new(Guard {
        scenario: String::new(),
        scratch_writes: std::env::var("TARCSWEB_BEHAVE_SCRATCH_WRITES").as_deref() == Ok("1"),
        scratch_only,
        resume: None,
        dropped: Vec::new(),
        sent: Vec::new(),
        panics: Vec::new(),
    }));
    let old_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(mut guard) = GUARD.get().and_then(|guard| guard.try_lock().ok()) {
            let location = info.location().map_or_else(String::new, |l| format!("{}:{}", l.file(), l.line()));
            guard.panics.push(format!("Panic at {location}"));
        }
        old_hook(info);
    }));
    window
        .spawn(cx, async move |cx| {
            let code = match run(config, entity, cx).await {
                Ok(()) => 0,
                Err(error) => {
                    eprintln!("behave: {error}");
                    1
                }
            };
            let _ = cx.update(|_, cx| cx.quit());
            std::process::exit(code);
        })
        .detach();
}

async fn run(config: Config, entity: WeakEntity<Desktop>, cx: &mut AsyncWindowContext) -> Result {
    fs::create_dir_all(&config.out).map_err(|e| e.to_string())?;
    let driver = Driver::spawn(&config.driver)?;
    let output = (
        env_f32("SHOT_WIDTH").unwrap_or(1600.),
        env_f32("SHOT_HEIGHT").unwrap_or(1000.),
    );
    let mut runner = Runner {
        entity,
        cx,
        driver,
        out: config.out.clone(),
        map: config.map,
        offset: (0., 0.),
        output,
        size: (0., 0.),
        session: None,
        scratch: None,
        sessions: Vec::new(),
        base_size: (0., 0.),
        deep: false,
        id: String::new(),
        attempt: 1,
        step: 0,
        shot: None,
        closed_shot: None,
        layout_parent: None,
        layout_skip: None,
        opened_box: None,
        asserts: Vec::new(),
        results: Vec::new(),
        captures: Vec::new(),
        connection_before_fixture: None,
        last_action: None,
    };
    runner.ready().await?;
    for scenario in &config.scenarios {
        let roster = if scenario.states.is_empty() {
            None
        } else {
            Some(runner.access(|app, _, _| app.store.roster.clone())?)
        };
        let first = runner.scenario(scenario, 1).await;
        let mut captures = std::mem::take(&mut runner.captures);
        let retry = if first.iter().any(|row| row.result == "fail")
            || captures.iter().any(|capture| capture["result"] == "fail")
        {
            if let Some(roster) = roster {
                runner.access(move |app, _, cx| {
                    app.store.replace_roster(roster);
                    app.stale = false;
                    app.prompt_suggestion = None;
                    app.panel_ui.settings_request = None;
                    app.panel_ui.settings_result = None;
                    cx.notify();
                })?;
            }
            let rows = runner.scenario(scenario, 2).await;
            captures.append(&mut runner.captures);
            Some(rows)
        } else {
            None
        };
        let rows: Vec<Row> = first
            .into_iter()
            .enumerate()
            .map(|(i, row)| match (&retry, row.result) {
                (Some(retry), "fail" | "na") if row.result == "fail" || retry[i].result == "pass" => {
                    let mut second = retry[i].clone();
                    second.attempts = Some(vec![row, retry[i].clone()]);
                    second
                }
                _ => row,
            })
            .collect();
        let counts = ["pass", "fail", "na"].map(|status| rows.iter().filter(|row| row.result == status).count());
        println!("{} {} pass, {} fail, {} na", scenario.id, counts[0], counts[1], counts[2]);
        save(&config.out, &config.run, &scenario.id, rows, captures)?;
    }
    Ok(())
}

fn save(out: &PathBuf, run: &str, id: &str, rows: Vec<Row>, captures: Vec<Value>) -> Result {
    let path = out.join("report.json");
    let mut report: Value = fs::read_to_string(&path)
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_else(|| json!({ "client": "native", "run": run, "results": [] }));
    report["client"] = json!("native");
    report["run"] = json!(run);
    let mut results: Vec<Value> = report["results"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|row| row["id"] != id)
        .collect();
    results.extend(rows.iter().map(|row| serde_json::to_value(row).unwrap_or(Value::Null)));
    report["results"] = Value::Array(results);
    if !captures.is_empty() {
        let mut all = report["captures"].as_array().cloned().unwrap_or_default();
        all.retain(|row| row["id"] != id);
        all.extend(captures);
        report["captures"] = Value::Array(all);
    }
    let dropped: Vec<Value> = guard().map(|g| g.dropped.clone()).unwrap_or_default();
    let mut all = report["dropped_writes"].as_array().cloned().unwrap_or_default();
    all.retain(|row| row["scenario"] != id);
    all.extend(dropped.into_iter().filter(|row| row["scenario"] == id));
    report["dropped_writes"] = Value::Array(all);
    let sent: Vec<Value> = guard().map(|g| g.sent.clone()).unwrap_or_default();
    let mut all = report["sent_writes"].as_array().cloned().unwrap_or_default();
    all.retain(|row| row["scenario"] != id);
    all.extend(sent.into_iter().filter(|row| row["scenario"] == id));
    report["sent_writes"] = Value::Array(all);
    report["input"] = json!("KWin EIS (libei) through kwin-mcp in the nested compositor; elements located over AT-SPI");
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    fs::write(&path, text + "\n").map_err(|e| e.to_string())
}

fn env_f32(name: &str) -> Option<f32> {
    std::env::var(name).ok()?.parse().ok()
}

fn round(value: f32) -> f64 {
    (f64::from(value) * 10.).round() / 10.
}

fn geometry(surface: Option<Rect>, anchor: Option<Rect>, window: (f32, f32)) -> Value {
    let (w, h) = window;
    let in_window = surface.is_some_and(|b| b.x >= -0.5 && b.y >= -0.5 && b.right() <= w + 0.5 && b.bottom() <= h + 0.5);
    let (Some(b), Some(a)) = (surface, anchor) else {
        return json!({ "box": surface, "anchor": anchor, "window": { "width": w, "height": h },
            "inWindow": in_window, "anchored": false, "dx": null, "dy": null });
    };
    let dx = b.x - a.x;
    let dy = if b.bottom() <= a.y { b.bottom() - a.y } else { b.y - a.bottom() };
    let horizontal = (a.x - b.right()).max(b.x - a.right()).max(0.);
    let vertical = (a.y - b.bottom()).max(b.y - a.bottom()).max(0.);
    json!({ "box": b, "anchor": a, "window": { "width": w, "height": h }, "inWindow": in_window,
        "dx": round(dx), "dy": round(dy), "horizontalGap": round(horizontal), "verticalGap": round(vertical),
        "anchored": horizontal.hypot(vertical) <= 24. })
}

type Layout = Vec<(String, Rect)>;

/// The trigger and its siblings. When the trigger is gone, the siblings come from the parent seen before.
fn layout_of(tree: &Tree, trigger: &Locator, hint: &mut Option<(String, String)>, skip: Option<&Locator>) -> Layout {
    let index = tree.find(trigger);
    let parent = match index {
        Some(i) => {
            let parent = tree.0[i].parent;
            *hint = tree.parent(i).map(|p| (tree.0[p].role.clone(), tree.0[p].name.clone()));
            Some(parent)
        }
        None => hint.as_ref().and_then(|(role, name)| {
            (0..tree.0.len()).find(|&i| tree.0[i].role == *role && tree.0[i].name == *name).map(|i| i as i64)
        }),
    };
    let Some(parent) = parent else {
        return Vec::new();
    };
    let mut seen: HashMap<String, usize> = HashMap::new();
    (0..tree.0.len())
        .filter(|&i| tree.0[i].parent == parent && !matches!(tree.0[i].role.as_str(), "menu" | "dialog"))
        // A trigger that becomes the surface (Copy turns into Copied) stays keyed as the trigger.
        .filter(|&i| Some(i) == index || skip.is_none_or(|skip| !tree.matches(i, skip)))
        .filter_map(|i| {
            let rect = tree.0[i].rect()?;
            if Some(i) == index {
                return Some(("trigger".to_owned(), rect));
            }
            let base = format!("{}:{}", tree.0[i].role, tree.0[i].name);
            let count = seen.entry(base.clone()).or_default();
            *count += 1;
            Some((format!("{base}#{count}"), rect))
        })
        .collect()
}

fn layout_result(states: &[(&str, Layout)]) -> (bool, Value) {
    let Some((_, baseline)) = states.first() else {
        return (true, json!({}));
    };
    let mut keys: Vec<&String> = states.iter().flat_map(|(_, boxes)| boxes.iter().map(|(key, _)| key)).collect();
    keys.sort();
    keys.dedup();
    let mut changed = Vec::new();
    let mut max_delta = 0f32;
    for key in keys {
        let first = baseline.iter().find(|(k, _)| k == key).map(|(_, r)| *r);
        for (state, boxes) in &states[1..] {
            let current = boxes.iter().find(|(k, _)| k == key).map(|(_, r)| *r);
            match (first, current) {
                (Some(a), Some(b)) => {
                    let delta = [a.x - b.x, a.y - b.y, a.width - b.width, a.height - b.height]
                        .into_iter()
                        .map(f32::abs)
                        .fold(0., f32::max);
                    max_delta = max_delta.max(delta);
                    if delta > 1. {
                        changed.push(json!({ "key": key, "state": state, "delta": round(delta) }));
                    }
                }
                (None, Some(_)) => changed.push(json!({ "key": key, "state": state, "kind": "appeared" })),
                (Some(_), None) => changed.push(json!({ "key": key, "state": state, "kind": "missing" })),
                (None, None) => {}
            }
        }
    }
    let states: serde_json::Map<String, Value> = states
        .iter()
        .map(|(name, boxes)| {
            let boxes: serde_json::Map<String, Value> =
                boxes.iter().map(|(k, r)| (k.clone(), json!(r))).collect();
            ((*name).to_owned(), Value::Object(boxes))
        })
        .collect();
    (changed.is_empty(), json!({ "maxDelta": round(max_delta), "changed": changed, "states": states }))
}

fn rows_of(tree: &Tree, entry: &Entry) -> Vec<usize> {
    let Some(surface) = entry.surface.as_ref().and_then(|s| tree.find(s)) else {
        return Vec::new();
    };
    tree.descendants(surface)
        .into_iter()
        .filter(|&i| entry.rows.contains(&tree.0[i].role) && tree.0[i].rect().is_some())
        .collect()
}

fn highlighted(tree: &Tree, entry: &Entry) -> Value {
    let rows = rows_of(tree, entry);
    let pick = rows
        .iter()
        .position(|&i| tree.0[i].has("focused"))
        .or_else(|| rows.iter().position(|&i| tree.0[i].has("selected")));
    json!({ "index": pick.map_or(-1, |p| p as i64), "row": pick.map(|p| tree.0[rows[p]].name.clone()),
        "count": rows.len(), "focus": tree.focused().map(|i| tree.0[i].label()) })
}

fn row_state(tree: &Tree, entry: &Entry) -> Value {
    let rows = rows_of(tree, entry);
    json!({
        "checked": rows.iter().filter(|&&i| tree.0[i].has("checked")).map(|&i| tree.0[i].name.clone()).collect::<Vec<_>>(),
        "names": rows.iter().map(|&i| tree.0[i].name.clone()).collect::<Vec<_>>(),
    })
}

fn open_tags(app: &Desktop, window: &mut Window, cx: &mut gpui::App) -> Vec<&'static str> {
    let dialog = window.has_active_dialog(cx);
    [
        app.chrome_menu_capture_state(),
        app.composer_capture_state(),
        app.conversation_find_open().then_some("header:search"),
        app.panel_ui.runbar.open.then_some("project-commands"),
        app.heads_up_capture_open().then_some("heads-up"),
        dialog.then_some("dialog"),
        (!app.store.connected()).then_some("disconnected"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

struct Runner<'a> {
    entity: WeakEntity<Desktop>,
    cx: &'a mut AsyncWindowContext,
    driver: Driver,
    out: PathBuf,
    map: HashMap<String, Entry>,
    offset: (f32, f32),
    output: (f32, f32),
    size: (f32, f32),
    session: Option<String>,
    scratch: Option<String>,
    sessions: Vec<String>,
    base_size: (f32, f32),
    deep: bool,
    id: String,
    attempt: u8,
    step: u32,
    shot: Option<String>,
    closed_shot: Option<PathBuf>,
    layout_parent: Option<(String, String)>,
    layout_skip: Option<Locator>,
    opened_box: Option<Rect>,
    asserts: Vec<String>,
    results: Vec<Row>,
    captures: Vec<Value>,
    connection_before_fixture: Option<crate::state::ConnectionState>,
    last_action: Option<Instant>,
}

impl Runner<'_> {
    fn scratch_only(&self) -> bool {
        guard().is_some_and(|guard| guard.scratch_only)
    }
    fn access<T>(
        &mut self,
        f: impl FnOnce(&mut Desktop, &mut Window, &mut gpui::Context<Desktop>) -> T,
    ) -> Result<T> {
        self.cx
            .update(|window, cx| self.entity.update(cx, |app, cx| f(app, window, cx)))
            .map_err(|error| error.to_string())?
            .map_err(|error| error.to_string())
    }

    fn with_window<T>(&mut self, f: impl FnOnce(&mut Window, &mut gpui::App) -> T) -> Result<T> {
        self.cx.update(f).map_err(|error| error.to_string())
    }

    async fn pause(&self, ms: u64) {
        self.cx.background_executor().timer(Duration::from_millis(ms)).await;
    }

    async fn call(&mut self, command: Value) -> Result<Value> {
        let io = self.driver.io.clone();
        let reply = self
            .cx
            .background_executor()
            .spawn(async move {
                let mut io = io.lock().map_err(|_| "driver lock".to_owned())?;
                writeln!(io.0, "{command}").map_err(|e| format!("driver write: {e}"))?;
                io.0.flush().map_err(|e| e.to_string())?;
                let mut line = String::new();
                io.1.read_line(&mut line).map_err(|e| format!("driver read: {e}"))?;
                serde_json::from_str::<Value>(&line).map_err(|e| format!("driver reply {line:?}: {e}"))
            })
            .await?;
        if reply["ok"] == true {
            Ok(reply["result"].clone())
        } else {
            Err(format!("driver: {}", reply["error"]))
        }
    }

    fn viewport(&mut self) -> (f32, f32) {
        self.with_window(|window, _| {
            let size = window.viewport_size();
            (f32::from(size.width), f32::from(size.height))
        })
        .unwrap_or(self.size)
    }

    fn to_output(&self, x: f32, y: f32) -> (i64, i64) {
        ((x + self.offset.0).round() as i64, (y + self.offset.1).round() as i64)
    }

    /// Finds the window origin in output coordinates: two pointer moves 10 px apart must land 10 px apart.
    async fn calibrate(&mut self, near: (f32, f32)) -> Result {
        let center = (self.output.0 / 2., self.output.1 / 2.);
        for (x, y) in [near, center, (center.0 - 200., center.1 - 150.), (center.0 + 200., center.1 + 150.)] {
            let (x, y) = (x.round(), y.round());
            let mut seen = Vec::new();
            for (dx, dy) in [(0., 0.), (10., 10.)] {
                self.call(json!({ "op": "move", "x": x + dx, "y": y + dy })).await?;
                self.pause(120).await;
                let at = self.with_window(|window, _| window.mouse_position())?;
                seen.push((f32::from(at.x), f32::from(at.y)));
            }
            let moved = ((seen[1].0 - seen[0].0) - 10.).abs() < 0.5 && ((seen[1].1 - seen[0].1) - 10.).abs() < 0.5;
            if moved {
                self.offset = (x - seen[0].0, y - seen[0].1);
                return Ok(());
            }
        }
        Err("Could not locate the window in the nested output".into())
    }

    async fn ready(&mut self) -> Result {
        let deadline = Instant::now() + Duration::from_secs(25);
        let scratch_only = self.scratch_only();
        let resume = std::env::var("TARCSWEB_GPUI_CAPTURE_RESUME").ok();
        let mut requested_resume = false;
        loop {
            let (connected, roster) = self.access(|app, _, _| {
                let roster: Vec<(String, String, bool)> = app
                    .store
                    .roster
                    .iter()
                    .map(|s| (s.id.clone(), s.cwd.clone(), s.group.is_none()))
                    .collect();
                (app.store.connected(), roster)
            })?;
            if connected && !roster.is_empty() {
                let wanted = std::env::var("TARCSWEB_BEHAVE_SESSION").ok();
                let is_scratch = |cwd: &str| {
                    if scratch_only {
                        scratch_directory().is_some_and(|root| root == std::path::Path::new(cwd))
                    } else {
                        cwd.ends_with("/gpui-scratch")
                    }
                };
                if scratch_only
                    && let Some(id) = resume.as_ref()
                    && !roster.iter().any(|(row, cwd, solo)| row == id && *solo && is_scratch(cwd))
                {
                    if !requested_resume {
                        self.resume_scratch(id)?;
                        requested_resume = true;
                    }
                    if Instant::now() > deadline {
                        return Err("The requested scratch session did not appear in the open roster".into());
                    }
                    self.pause(100).await;
                    continue;
                }
                self.sessions = SCRATCH
                    .iter()
                    .filter(|id| roster.iter().any(|(rid, cwd, solo)| rid == *id && *solo && is_scratch(cwd)))
                    .map(|id| (*id).to_owned())
                    .collect();
                if self.sessions.is_empty() {
                    self.sessions = roster
                        .iter()
                        .filter(|(_, cwd, solo)| is_scratch(cwd) && *solo)
                        .map(|(id, _, _)| id.clone())
                        .collect();
                }
                self.session = wanted.filter(|id| !scratch_only || self.sessions.contains(id))
                    .or_else(|| self.sessions.first().cloned());
                if scratch_only && self.session.is_none() {
                    return Err("No verified scratch session is open in the server roster".into());
                }
                self.scratch = self.session.clone();
                break;
            }
            if Instant::now() > deadline {
                return Err("The app did not connect to the server".into());
            }
            self.pause(100).await;
        }
        self.size = self.viewport();
        self.base_size = self.size;
        self.select_session().await?;
        self.call(json!({ "op": "ping" })).await?;
        let center = (self.output.0 / 2., self.output.1 / 2.);
        self.calibrate(center).await?;
        // AT-SPI registers the window a little after the first frame.
        for _ in 0..60 {
            if !self.tree(false).await?.0.is_empty() {
                return Ok(());
            }
            self.pause(150).await;
        }
        Err("The app never appeared on the accessibility bus".into())
    }

    fn resume_scratch(&mut self, id: &str) -> Result {
        if let Some(mut guard) = guard().filter(|guard| guard.scratch_writes) {
            guard.resume = Some(id.to_owned());
        } else {
            return Err("Resuming the scratch session requires TARCSWEB_BEHAVE_SCRATCH_WRITES=1".into());
        }
        let outcome = self.access(|app, window, cx| app.capture_composer_menu(window, cx));
        let unused = guard().and_then(|mut guard| guard.resume.take()).is_some();
        outcome?;
        if unused {
            return Err("The capture resume hook rejected the scratch session ID".into());
        }
        Ok(())
    }

    async fn select_session(&mut self) -> Result {
        let Some(id) = self.session.clone() else {
            return Ok(());
        };
        if !self.access(|app, _, _| app.is_selected(&id))? {
            let target = id.clone();
            self.access(move |app, window, cx| app.select(target, window, cx))?;
        }
        for _ in 0..80 {
            if self.access(|app, _, _| app.is_selected(&id) && app.store.active.loaded_events > 0)? {
                break;
            }
            self.pause(100).await;
        }
        self.pause(600).await;
        Ok(())
    }

    async fn tree(&mut self, full: bool) -> Result<Tree> {
        let skip: &[&str] = if full || self.deep { &[] } else { &["log"] };
        let value = self.call(json!({ "op": "tree", "skip": skip })).await?;
        serde_json::from_value::<Vec<Node>>(value).map(Tree).map_err(|e| e.to_string())
    }

    async fn click_at(&mut self, x: f32, y: f32, button: &str) -> Result {
        let (x, y) = self.to_output(x, y);
        self.call(json!({ "op": "click", "x": x, "y": y, "button": button })).await.map(|_| ())
    }

    async fn move_to(&mut self, x: f32, y: f32) -> Result {
        let (x, y) = self.to_output(x, y);
        self.call(json!({ "op": "move", "x": x, "y": y })).await.map(|_| ())
    }

    async fn key(&mut self, key: &str) -> Result {
        // Escape interrupts the selected session's turn, so it is only pressed on the scenario's session.
        if key == "Escape"
            && let Some(id) = self.session.clone()
            && !self.access(move |app, _, _| app.is_selected(&id))?
        {
            self.select_session().await?;
        }
        self.call(json!({ "op": "key", "key": key })).await.map(|_| ())
    }

    async fn wheel(&mut self, x: f32, y: f32, notches: i32) -> Result {
        let (x, y) = self.to_output(x, y);
        self.call(json!({ "op": "wheel", "x": x, "y": y, "notches": notches })).await.map(|_| ())
    }

    async fn locate(&mut self, loc: &Locator) -> Result<Option<Rect>> {
        Ok(self.tree(false).await?.rect(loc))
    }

    async fn click(&mut self, loc: &Locator, button: &str) -> Result {
        let rect = self
            .locate(loc)
            .await?
            .ok_or_else(|| format!("Element not found: {loc:?}"))?;
        let (x, y) = rect.center();
        self.click_at(x, y, button).await
    }

    async fn capture(&mut self, name: &str) -> Result<String> {
        self.step += 1;
        let file = format!(
            "{}-{:02}-{name}{}.png",
            self.id,
            self.step,
            if self.attempt == 2 { "-retry" } else { "" }
        );
        let path = self.out.join(&file);
        self.capture_to(&path).await?;
        self.shot = Some(file.clone());
        Ok(file)
    }

    async fn capture_to(&mut self, path: &PathBuf) -> Result {
        let (w, h) = self.viewport();
        let area = [self.offset.0.round(), self.offset.1.round(), w.round(), h.round()];
        self.call(json!({ "op": "shot", "path": path, "area": area })).await.map(|_| ())
    }

    fn record(&mut self, key: &str, pass: Option<bool>, measured: Value, note: impl Into<String>) {
        if !self.asserts.iter().any(|a| a == key) {
            return;
        }
        let row = Row {
            id: self.id.clone(),
            check: key.to_owned(),
            result: match pass {
                None => "na",
                Some(true) => "pass",
                Some(false) => "fail",
            },
            measured,
            shot: self.shot.clone(),
            note: note.into(),
            attempts: None,
        };
        self.results.retain(|r| r.check != key);
        self.results.push(row);
    }

    fn has(&self, key: &str) -> bool {
        self.asserts.iter().any(|a| a == key)
    }

    fn tags(&mut self) -> Result<Vec<&'static str>> {
        self.access(|app, window, cx| open_tags(app, window, cx))
    }

    /// Bounds of the scenario surface, from AT-SPI or from a pixel diff against the closed shot.
    async fn surface_of(&mut self, entry: &Entry) -> Result<Option<Rect>> {
        if entry.pixels {
            if let Some(state) = entry.state.clone()
                && !self.tags()?.contains(&state.as_str())
            {
                return Ok(None);
            }
            let Some(closed) = self.closed_shot.clone() else {
                return Ok(None);
            };
            let open = self.out.join(format!(".{}-probe.png", self.id));
            self.capture_to(&open).await?;
            let anchor = match &entry.trigger {
                Some(trigger) => self.locate(trigger).await?,
                None => None,
            };
            let hover = entry.open == "hover";
            let exclude: Vec<[f32; 4]> = if hover {
                Vec::new()
            } else {
                anchor.map(|r| [r.x - 10., r.y - 10., r.width + 20., r.height + 20.]).into_iter().collect()
            };
            let near = if hover {
                let at = self.with_window(|window, _| window.mouse_position())?;
                Some([f32::from(at.x) - 24., f32::from(at.y) - 24., 48., 48.])
            } else {
                anchor.map(|r| [r.x - 16., r.y - 16., r.width + 32., r.height + 32.])
            };
            let mut found = None;
            // Dark cards barely differ from the page, so a small hit is retried with a lower threshold.
            for threshold in [18, 6] {
                let value = self
                    .call(json!({ "op": "diffbox", "a": closed, "b": open, "exclude": exclude, "near": near, "threshold": threshold }))
                    .await?;
                found = serde_json::from_value::<Option<[f32; 4]>>(value)
                    .ok()
                    .flatten()
                    .map(|[x, y, width, height]| Rect { x, y, width, height });
                if hover || found.is_some_and(|r| r.width * r.height >= 20_000.) {
                    break;
                }
            }
            let _ = fs::remove_file(&open);
            return Ok(found);
        }
        match &entry.surface {
            Some(surface) => self.locate(surface).await,
            None => Ok(None),
        }
    }

    async fn visible(&mut self, entry: &Entry) -> Result<bool> {
        if let Some(check) = entry.open_check.clone() {
            return Ok(self.locate(&check).await?.is_some());
        }
        if entry.pixels {
            return Ok(match entry.state.clone() {
                Some(state) => self.tags()?.contains(&state.as_str()),
                None => self.surface_of(entry).await?.is_some(),
            });
        }
        Ok(self.surface_of(entry).await?.is_some())
    }

    async fn wait_visible(&mut self, entry: &Entry, ms: u64) -> Result<bool> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if self.visible(entry).await? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.pause(40).await;
        }
    }

    async fn wait_hidden(&mut self, entry: &Entry, ms: u64) -> Result<bool> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if !self.visible(entry).await? {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.pause(40).await;
        }
    }

    async fn wait_locator(&mut self, loc: &Locator, ms: u64) -> Result<Option<Rect>> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if let Some(rect) = self.locate(loc).await? {
                return Ok(Some(rect));
            }
            if Instant::now() >= deadline {
                return Ok(None);
            }
            self.pause(40).await;
        }
    }

    async fn wait_locator_gone(&mut self, loc: &Locator, ms: u64) -> Result<bool> {
        let deadline = Instant::now() + Duration::from_millis(ms);
        loop {
            if self.locate(loc).await?.is_none() {
                return Ok(true);
            }
            if Instant::now() >= deadline {
                return Ok(false);
            }
            self.pause(40).await;
        }
    }

    fn entry(&self, id: &str) -> Entry {
        let entry = self.map.get(id).cloned().unwrap_or_default();
        match entry.like.as_deref().and_then(|like| self.map.get(like)) {
            Some(base) => base.clone(),
            None => entry,
        }
    }

    async fn clear_composer(&mut self) -> Result {
        let empty = self.access(|app, _, cx| app.composer.read(cx).value().is_empty())?;
        if empty {
            return Ok(());
        }
        let composer = Locator { role: Some("entry".into()), name: Some("Message".into()), ..Default::default() };
        if self.locate(&composer).await?.is_some() {
            self.click(&composer, "left").await?;
            self.key("ctrl+a").await?;
            self.key("BackSpace").await?;
            self.pause(150).await;
        }
        Ok(())
    }

    /// Performs the scenario's open action and waits up to 500 ms for the surface.
    async fn open(&mut self, id: &str) -> Result<Value> {
        let entry = self.entry(id);
        let trigger = entry.trigger.clone().ok_or("No trigger mapped")?;
        if entry.pixels && id == self.id {
            let closed = self.out.join(format!(".{}-closed.png", self.id));
            self.capture_to(&closed).await?;
            self.closed_shot = Some(closed);
        }
        let started = match entry.open.as_str() {
            "via" | "right-via" => {
                let button = if entry.open == "right-via" { "right" } else { "left" };
                self.click(&trigger, button).await?;
                let via = entry.via.clone().ok_or("No via row mapped")?;
                self.wait_locator(&via, 1500).await?.ok_or("The intermediate menu did not open")?;
                self.pause(200).await;
                self.click(&via, "left").await?;
                Instant::now()
            }
            "key" => {
                self.click(&trigger, "left").await?;
                self.pause(120).await;
                self.key(entry.key.as_deref().unwrap_or("Escape")).await?;
                if let Some(text) = entry.text.clone() {
                    self.pause(300).await;
                    self.call(json!({ "op": "type", "text": text })).await?;
                }
                Instant::now()
            }
            "type" => {
                self.click(&trigger, "left").await?;
                self.clear_composer().await?;
                let text = entry.text.clone().unwrap_or_default();
                self.call(json!({ "op": "type", "text": text })).await?;
                Instant::now()
            }
            "hover" => {
                let rect = self.locate(&trigger).await?.ok_or("Hover target not found")?;
                let [fx, fy] = entry.hover_at.unwrap_or([0.5, 0.5]);
                self.move_to(rect.x + rect.width * fx, rect.y + rect.height * fy).await?;
                Instant::now()
            }
            "fixture" if entry.fixture.is_some() => {
                let fixture = entry.fixture.clone().unwrap_or_default();
                self.fixture(&fixture).await?;
                Instant::now()
            }
            "fixture" => {
                // Same row the web runner pushes: a local, dismissable heads-up for the scratch session.
                let notice: crate::protocol::HeadsUp = serde_json::from_value(json!({
                    "id": "behavior-heads-up", "need": true, "text": "Behavior fixture: check the heads-up",
                    "detail": "", "action": null, "dismissable": true,
                }))
                .map_err(|e| e.to_string())?;
                self.access(move |app, _, cx| {
                    if let Some(id) = app.store.current.clone() {
                        app.store.notifications.entry(id).or_default().heads_ups.push(notice);
                        cx.notify();
                    }
                })?;
                Instant::now()
            }
            button => {
                let button = if button == "right" { "right" } else { "left" };
                self.click(&trigger, button).await?;
                Instant::now()
            }
        };
        // In-app state is checked every 4 ms; AT-SPI confirms the box.
        let state = entry.state.clone();
        let mut ms = None;
        let mut early = None;
        while started.elapsed() < Duration::from_millis(1500) {
            let open = match &state {
                Some(tag) => self.tags()?.contains(&tag.as_str()),
                None if entry.open_check.is_none() => {
                    early = self.surface_of(&entry).await?;
                    early.is_some()
                }
                None => self.visible(&entry).await?,
            };
            if open {
                ms = Some(started.elapsed().as_millis() as u64);
                break;
            }
            self.pause(4).await;
        }
        let present = early.is_some() || (ms.is_some() && self.wait_visible(&entry, 900).await?);
        // Short-lived surfaces (a reconnect) may be gone before the next step, so keep their first box.
        self.opened_box = match early {
            Some(rect) => Some(rect),
            None if present => self.surface_of(&entry).await?,
            None => None,
        };
        self.pause(250).await;
        Ok(json!({ "shown": present && ms.is_some_and(|ms| ms <= 500), "ms": ms, "present": present }))
    }

    async fn show(&mut self, id: &str) -> Result<bool> {
        let entry = self.entry(id);
        if self.visible(&entry).await? {
            return Ok(true);
        }
        self.open(id).await?;
        self.visible(&entry).await
    }

    async fn layout(&mut self, trigger: &Option<Locator>) -> Result<Layout> {
        let Some(trigger) = trigger else {
            return Ok(Vec::new());
        };
        let tree = self.tree(false).await?;
        let mut hint = self.layout_parent.take();
        let skip = self.layout_skip.clone();
        let layout = layout_of(&tree, trigger, &mut hint, skip.as_ref());
        self.layout_parent = hint;
        Ok(layout)
    }

    async fn geometry(&mut self, entry: &Entry) -> Result<Value> {
        let surface = self.surface_of(entry).await?;
        let anchor = match &entry.trigger {
            Some(trigger) => self.locate(trigger).await?,
            None => None,
        };
        let window = self.viewport();
        Ok(geometry(surface, anchor, window))
    }

    /// Everything a stray click could change outside the surface itself.
    fn signature(&mut self) -> Result<Value> {
        self.access(|app, _, cx| {
            json!({
                "session": app.store.current,
                "panel": format!("{:?}", std::mem::discriminant(&app.panel)),
                "hidden": app.panel_ui.hidden,
                "expanded": app.panel_ui.expanded,
                "layout": format!("{:?}", app.panel_ui.preferences.dock_layout),
                "draft": app.composer.read(cx).value().to_string(),
                "scroll": f32::from(app.list.scroll_px_offset_for_scrollbar().y),
            })
        })
    }

    async fn outside_click(&mut self, entry: &Entry) -> Result<Option<Value>> {
        let tree = self.tree(true).await?;
        let surface = self.surface_of(entry).await?;
        let anchor = match &entry.trigger {
            Some(trigger) => tree.rect(trigger),
            None => None,
        };
        let (w, h) = self.viewport();
        for x in [12., w - 12., w / 2., w / 4., w * 3. / 4.] {
            for y in [h / 2., h - 12., 12., h / 4., h * 3. / 4.] {
                if surface.is_some_and(|r| r.contains(x, y)) || anchor.is_some_and(|r| r.contains(x, y)) {
                    continue;
                }
                let hit = tree.hit(x, y);
                if hit.is_some_and(|i| tree.interactive(i)) {
                    continue;
                }
                let under = hit.map(|i| tree.0[i].label());
                let before = self.signature()?;
                self.click_at(x, y, "left").await?;
                let closed = self.wait_hidden(entry, 750).await?;
                self.pause(150).await;
                let after = self.signature()?;
                let changed: Vec<String> = before
                    .as_object()
                    .map(|b| b.iter().filter(|(k, v)| after.get(k.as_str()) != Some(*v)).map(|(k, _)| k.clone()).collect())
                    .unwrap_or_default();
                return Ok(Some(json!({ "x": round(x), "y": round(y), "under": under, "closed": closed,
                    "activatedBehind": !changed.is_empty(), "changed": changed })));
            }
        }
        Ok(None)
    }

    fn behind(&mut self) -> Result<Value> {
        self.access(|app, _, _| {
            let max = app.list.max_offset_for_scrollbar();
            let at = app.list.scroll_px_offset_for_scrollbar();
            let side_max = app.sidebar_scroll.max_offset();
            let side = app.sidebar_scroll.offset();
            json!([
                { "element": "conversation", "top": f32::from(at.y), "max": f32::from(max.y) },
                { "element": "sidebar", "top": f32::from(side.y), "max": f32::from(side_max.y) },
            ])
        })
    }

    async fn scroll_probe(&mut self, entry: &Entry) -> Result<(Option<bool>, Value, String)> {
        let tree = self.tree(false).await?;
        let surface = self.surface_of(entry).await?;
        let target = entry.wheel.as_ref().and_then(|w| tree.rect(w)).or(surface);
        let behind = self.behind()?;
        let scrollable = behind
            .as_array()
            .is_some_and(|rows| rows.iter().any(|row| row["max"].as_f64().unwrap_or(0.).abs() > 1.));
        let (w, h) = self.viewport();
        let point = target.and_then(|t| {
            let (left, right) = (t.x.max(0.), t.right().min(w));
            let (top, bottom) = (t.y.max(0.), t.bottom().min(h));
            let zones = [0.5, 0.25, 0.75];
            zones
                .iter()
                .flat_map(|a| zones.iter().map(move |b| (left + (right - left) * a, top + (bottom - top) * b)))
                .find(|(x, y)| {
                    tree.hit(*x, *y).is_some_and(|i| {
                        tree.0[i].rect().is_some_and(|r| t.contains(r.x + 0.5, r.y + 0.5))
                    })
                })
                .or(Some(((left + right) / 2., (top + bottom) / 2.)))
        });
        let prep = json!({ "point": point.map(|(x, y)| json!({ "x": round(x), "y": round(y) })),
            "target": target, "behind": behind, "scrollableBehind": scrollable });
        let Some((x, y)) = point.filter(|_| scrollable) else {
            return Ok((None, prep, "No hit-testable wheel region or scrollable content behind the surface.".into()));
        };
        self.move_to(x, y).await?;
        self.pause(120).await;
        let mut samples = vec![self.behind()?];
        for notches in [-25, -10, 25, 10] {
            self.wheel(x, y, notches).await?;
            self.pause(160).await;
            samples.push(self.behind()?);
        }
        let first = samples[0].clone();
        let contained = samples.iter().all(|sample| {
            sample.as_array().into_iter().flatten().zip(first.as_array().into_iter().flatten()).all(|(a, b)| {
                (a["top"].as_f64().unwrap_or(0.) - b["top"].as_f64().unwrap_or(0.)).abs() <= 0.5
            })
        });
        Ok((Some(contained), json!({ "prep": prep, "samples": samples, "contained": contained }), String::new()))
    }

    async fn keyboard_probe(&mut self, entry: &Entry) -> Result<(Option<bool>, Value, String)> {
        self.pause(200).await;
        let tree = self.tree(false).await?;
        let on_open = highlighted(&tree, entry);
        if on_open["count"] == 0 {
            return Ok((None, json!({ "onOpen": on_open }), "No selectable rows were available.".into()));
        }
        if entry.focus_by_tab && on_open["index"] == -1 {
            self.key("Tab").await?;
            self.pause(120).await;
            self.capture("keyboard-focus").await?;
        }
        // Like the web runner's `.focus()` on the first row, so the arrows reach the surface.
        if entry.focus_first && on_open["index"] == -1
            && let Some(&first) = rows_of(&tree, entry).first()
        {
            self.call(json!({ "op": "focus", "path": tree.0[first].path })).await?;
            self.pause(160).await;
            self.capture("keyboard-focus").await?;
        }
        let initial = highlighted(&self.tree(false).await?, entry);
        let before_shot = self.out.join(format!(".{}-keys.png", self.id));
        self.capture_to(&before_shot).await?;
        // A highlight may live inside the surface without AT-SPI focus or selection; pixels catch it.
        let surface = self.surface_of(entry).await?;
        let mut visual = Value::Null;
        let mut moved = false;
        let mut selected = initial.clone();
        for key in ["Down", "Up"] {
            self.key(key).await?;
            self.pause(140).await;
            selected = highlighted(&self.tree(false).await?, entry);
            if selected["index"].as_i64().unwrap_or(-1) >= 0 && selected["index"] != initial["index"] {
                moved = true;
                break;
            }
            let after_shot = self.out.join(format!(".{}-keys2.png", self.id));
            self.capture_to(&after_shot).await?;
            let area = surface.map(|r| [r.x, r.y, r.width, r.height]);
            let changed = self
                .call(json!({ "op": "diffbox", "a": before_shot, "b": after_shot, "threshold": 6, "area": area }))
                .await?;
            let _ = fs::remove_file(&after_shot);
            let inside = serde_json::from_value::<Option<[f32; 4]>>(changed.clone())
                .ok()
                .flatten()
                .zip(surface)
                .is_some_and(|([x, y, w, h], s)| s.contains(x + w / 2., y + h / 2.) && h > 4.);
            visual = json!({ "key": key, "diff": changed, "insideSurface": inside });
            if inside {
                moved = true;
                break;
            }
        }
        let _ = fs::remove_file(&before_shot);
        if !moved {
            return Ok((Some(false), json!({ "onOpen": on_open, "initial": initial, "selected": selected, "visual": visual }),
                "Arrow keys did not move the highlight.".into()));
        }
        let avoided = |row: &Value| {
            row["row"].as_str().is_some_and(|name| entry.avoid.iter().any(|a| name.starts_with(a.as_str())))
        };
        let mut hops = 0;
        while avoided(&selected) && hops < 4 {
            self.key("Down").await?;
            self.pause(120).await;
            selected = highlighted(&self.tree(false).await?, entry);
            hops += 1;
        }
        self.capture("keyboard-highlight").await?;
        if avoided(&selected) || (selected["row"].is_null() && !entry.avoid.is_empty()) {
            return Ok((Some(true), json!({ "onOpen": on_open, "initial": initial, "selected": selected, "visual": visual }),
                "Arrow keys moved the highlight. Enter was skipped because the highlighted row is unsafe to activate.".into()));
        }
        let before_tree = self.tree(false).await?;
        let before = row_state(&before_tree, entry);
        let draft_before = self.access(|app, _, cx| app.composer.read(cx).value().to_string())?;
        let session_before = self.access(|app, _, _| app.store.current.clone())?;
        let dropped_before = guard().map_or(0, |g| g.dropped.len());
        self.key("Return").await?;
        self.pause(480).await;
        let closed = !self.visible(entry).await?;
        let after_tree = self.tree(false).await?;
        let after = row_state(&after_tree, entry);
        let draft_after = self.access(|app, _, cx| app.composer.read(cx).value().to_string())?;
        let session_after = self.access(|app, _, _| app.store.current.clone())?;
        let dropped: Vec<Value> = guard().map(|g| g.dropped[dropped_before..].to_vec()).unwrap_or_default();
        let draft_changed = draft_before != draft_after;
        let changed_page = !closed && before["names"] != after["names"];
        let selection = before["checked"] != after["checked"];
        let switched = session_before != session_after;
        let dialog = self.tags()?.contains(&"dialog");
        let pane_shown = selected["row"].as_str().is_some_and(|row| {
            after_tree.0.iter().any(|n| n.role == "scroll pane" && n.name == row)
        });
        let activated = closed || draft_changed || changed_page || selection || switched || pane_shown || !dropped.is_empty();
        let measured = json!({ "onOpen": on_open, "initial": initial, "selected": selected, "visual": visual,
            "closed": closed, "draftChanged": draft_changed, "changedPage": changed_page, "selection": after["checked"],
            "switchedSession": switched, "paneShown": pane_shown, "dialogOpened": dialog, "dropped": dropped });
        Ok((Some(activated), measured, if activated { String::new() } else { "Enter did not activate the highlighted row.".into() }))
    }

    async fn resize(&mut self, width: f32, height: f32) -> Result {
        self.with_window(move |window, _| window.resize(size(px(width), px(height))))?;
        self.pause(550).await;
        let near = (self.offset.0 + 40., self.offset.1 + 40.);
        self.calibrate(near).await
    }

    /// Restores the starting state between attempts without measuring anything.
    async fn reset(&mut self, setup: Option<String>) -> Result {
        let dock_layout = match setup.as_deref() {
            Some("sidebar" | "sidebar-search") => crate::dock::DockLayout::Sidebar,
            Some("rail") => crate::dock::DockLayout::Rail,
            _ => crate::dock::DockLayout::Top,
        };
        let minimized = setup.as_deref() == Some("work-min");
        let connection = self.connection_before_fixture.take();
        let (w, h) = self.size;
        if self.viewport() != (w, h) {
            self.resize(w, h).await?;
        }
        self.access(move |app, window, cx| {
            if let Some(connection) = connection {
                app.store.connection = connection;
            }
            app.close_chrome_menu(window, cx);
            app.dismiss_composer_overlay(cx);
            app.close_heads_up_stack(cx);
            app.close_conversation_find(window, cx);
            app.close_project_commands();
            window.close_all_dialogs(cx);
            app.panel_ui.hidden = minimized;
            app.panel_ui.expanded = false;
            app.panel = PanelId::Tasks;
            app.panel_ui.preferences.dock_layout = dock_layout;
            cx.notify();
        })?;
        self.pause(300).await;
        self.select_session().await?;
        self.clear_composer().await?;
        if let Some(setup) = setup.as_deref().filter(|s| s.starts_with("area:")) {
            self.area_setup(setup).await?;
        } else {
            // Test images from the composer and viewer scenarios never leak into others.
            self.access(|app, window, cx| app.behave_reset_tray(Vec::new(), window, cx))?;
        }
        if setup.as_deref() == Some("notices") {
            let notices: Vec<crate::protocol::HeadsUp> = serde_json::from_value(json!([
                { "id": "behavior-heads-up-1", "need": true, "text": "Behavior fixture: first heads-up",
                  "detail": "", "action": null, "dismissable": true },
                { "id": "behavior-heads-up-2", "need": true, "text": "Behavior fixture: second heads-up",
                  "detail": "", "action": null, "dismissable": true }]))
            .map_err(|e| e.to_string())?;
            self.access(move |app, _, cx| {
                if let Some(id) = app.store.current.clone() {
                    app.store.notifications.entry(id).or_default().heads_ups.extend(notices);
                    cx.notify();
                }
            })?;
            self.pause(500).await;
        }
        self.access(|app, window, cx| {
            app.dismiss_composer_overlay(cx);
            window.close_all_dialogs(cx);
            cx.notify();
        })?;
        let (w, h) = self.viewport();
        self.move_to(w * 0.3, h * 0.5).await?;
        self.pause(500).await;
        Ok(())
    }

    async fn scenario(&mut self, scenario: &Scenario, attempt: u8) -> Vec<Row> {
        self.id = scenario.id.clone();
        self.attempt = attempt;
        self.step = 0;
        self.shot = None;
        self.asserts = scenario.asserts.clone();
        self.results.clear();
        self.captures.clear();
        self.layout_parent = None;
        if let Some(mut guard) = guard() {
            guard.scenario = scenario.id.clone();
        }
        let panics_before = guard().map_or(0, |g| g.panics.len());
        let entry = self.entry(&scenario.id);
        self.deep = entry.deep;
        // The surface itself is not one of the trigger's siblings that must hold still.
        self.layout_skip = entry.surface.clone();
        self.session = scenario.session.clone().or_else(|| self.scratch.clone());
        self.size = scenario
            .size
            .as_deref()
            .and_then(|size| size.split_once('x'))
            .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
            .unwrap_or(self.base_size);
        let outside_scratch = self.scratch_only()
            && scenario.session.as_ref().is_some_and(|id| !self.sessions.contains(id));
        let outcome = if outside_scratch {
            Err(format!("{UNAVAILABLE}This legacy scenario requires a session outside the scratch roster."))
        } else {
            match self.reset(entry.setup.clone()).await {
                Ok(()) => match self.reveal_row(scenario.row.clone().or_else(|| entry.row.clone())).await {
                    Ok(()) if scenario.id == "dock.sidebar-resize" => self.sidebar_resize(&entry).await,
                    Ok(()) if !scenario.states.is_empty() => self.capture_states(&scenario.states, &entry).await,
                    Ok(()) => self.flow(&scenario.id, entry).await,
                    Err(error) => Err(error),
                },
                Err(error) => Err(error),
            }
        };
        if let Err(error) = outcome {
            let unavailable = error.starts_with(UNAVAILABLE);
            if !unavailable {
                let _ = self.capture("error").await;
            }
            let note = error.trim_start_matches(UNAVAILABLE).to_owned();
            if !scenario.states.is_empty() {
                self.captures = scenario.states.iter().map(|name| json!({
                    "id": self.id,
                    "state": name,
                    "attempt": self.attempt,
                    "result": if unavailable { "na" } else { "fail" },
                    "note": if unavailable { "unreachable-readonly" } else { note.as_str() },
                    "reason": note,
                })).collect();
            }
            for key in scenario.asserts.clone() {
                if key == "no_crash" || self.results.iter().any(|r| r.check == key) {
                    continue;
                }
                self.record(&key, if unavailable { None } else { Some(false) }, json!({}), note.clone());
            }
        }
        let (panics, dropped) = guard()
            .map(|g| {
                (
                    g.panics[panics_before..].to_vec(),
                    g.dropped.iter().filter(|d| d["scenario"] == scenario.id).cloned().collect::<Vec<_>>(),
                )
            })
            .unwrap_or_default();
        let alive = self.access(|_, _, _| ()).is_ok();
        self.record("no_crash", Some(alive && panics.is_empty()), json!({ "panics": panics, "dropped": dropped }), "");
        if let Some(path) = self.closed_shot.take() {
            let _ = fs::remove_file(path);
        }
        self.deep = false;
        self.session = self.scratch.clone();
        self.size = self.base_size;
        let _ = self.reset(None).await;
        scenario
            .asserts
            .iter()
            .map(|key| {
                self.results.iter().find(|r| r.check == *key).cloned().unwrap_or(Row {
                    id: scenario.id.clone(),
                    check: key.clone(),
                    result: "na",
                    measured: json!({}),
                    shot: self.shot.clone(),
                    note: if scenario.states.is_empty() {
                        "The required state was unavailable.".into()
                    } else {
                        self.unmeasured_reason(key)
                    },
                    attempts: None,
                })
            })
            .collect()
    }

    async fn flow(&mut self, id: &str, entry: Entry) -> Result {
        if self.session.is_none() && !matches!(id, "menu.app" | "popover.header-globe") && !id.starts_with("dialog.") {
            return Err(format!("{UNAVAILABLE}No open scratch session from the capture allowlist."));
        }
        for step in entry.setup_chain.clone() {
            if step.role.as_deref() == Some("key") {
                self.key(step.name.as_deref().unwrap_or("Escape")).await?;
                self.pause(600).await;
                continue;
            }
            self.wait_locator(&step, 2000).await?.ok_or_else(|| format!("Setup step not found: {step:?}"))?;
            self.click(&step, "left").await?;
            self.pause(450).await;
        }
        if id.starts_with("layout.") {
            return self.layout_check(&entry).await;
        }
        if id == "composer.attachment-remove" {
            return self.attachment_remove(&entry).await;
        }
        if id == "composer.long-draft" {
            return self.long_draft().await;
        }
        if !entry.steps.is_empty() {
            return self.run_steps(&entry.steps).await;
        }
        if let Some(kind) = id.strip_prefix("conversation.").filter(|k| *k != "scroll") {
            return self.conversation_state(kind, &entry).await;
        }
        if id == "dock.close-shortcut" {
            let session = self.session.clone().ok_or("No scratch session selected")?;
            let safe = self.access(|app, _, _| app.store.selected().is_some_and(|s| {
                s.id == session && s.cwd.ends_with("/gpui-scratch")
            }))?;
            let guarded = guard().is_some_and(|guard| !guard.scratch_writes);
            if !safe || !guarded {
                return Err("The close probe requires a selected scratch session and blocked server writes".into());
            }
            let trigger = entry.trigger.as_ref().ok_or("No close shortcut trigger mapped")?;
            self.click(trigger, "left").await?;
            self.key("ctrl+w").await?;
            self.pause(300).await;
            let sent = guard().is_some_and(|guard| guard.dropped.iter().any(|request| {
                request["scenario"] == id && request["type"] == "close"
                    && request["sessionId"] == session && request["scratch"] == true
            }));
            self.capture("close-request").await?;
            self.record("close_requested", Some(sent), json!({ "blocked": sent }), "The server write guard intercepted the close.");
            return Ok(());
        }
        self.capture("closed").await?;
        let closed = self.out.join(format!(".{}-closed.png", self.id));
        self.capture_to(&closed).await?;
        self.closed_shot = Some(closed);
        let baseline: Vec<String> = self.tree(false).await?.0.iter().map(Node::label).collect();
        if entry.setup.as_deref() == Some("work") {
            if let Some(restore) = entry.parts.get("restore").cloned()
                && self.locate(&restore).await?.is_some()
            {
                self.click(&restore, "left").await?;
                self.pause(400).await;
                self.capture("work-open").await?;
            }
        }
        if id == "conversation.scroll" {
            return self.conversation_scroll(&entry).await;
        }
        if let Some(reveal) = entry.parts.get("reveal").cloned()
            && let Some(rect) = self.locate(&reveal).await?
        {
            // Hover-only controls need the pointer over their container first.
            let (x, y) = rect.center();
            self.move_to(x, y).await?;
            self.pause(400).await;
        }
        let mut states: Vec<(&str, Layout)> = Vec::new();
        if self.has("no_layout_shift") {
            states.push(("closed", self.layout(&entry.trigger).await?));
            if let Some(trigger) = &entry.trigger
                && let Some(rect) = self.locate(trigger).await?
            {
                let (x, y) = rect.center();
                self.move_to(x, y).await?;
                self.pause(340).await;
            }
            states.push(("hover", self.layout(&entry.trigger).await?));
            self.capture("hover").await?;
        }
        let opened = self.open(id).await?;
        self.capture("open").await?;
        if std::env::var_os("TARCSWEB_BEHAVE_DUMP").is_some() {
            let tree = self.call(json!({ "op": "tree", "skip": [] })).await?;
            let _ = fs::write(self.out.join(format!("{}-tree.json", self.id)), tree.to_string());
        }
        let fixture_note = match id {
            "heads-up" => "Local heads-up fixture rows from the capture hook (no server event).",
            "dialog.confirm-quit" => "Real quit-check reply from the live server. Only Escape is used to exit.",
            _ => "",
        };
        self.record("opens", Some(opened["shown"] == true), opened.clone(), fixture_note);
        let visible_now = self.visible(&entry).await?;
        let shown = visible_now || self.opened_box.is_some();
        let mut bounds = self.geometry(&entry).await?;
        if !visible_now && let Some(early) = self.opened_box {
            let anchor = match &entry.trigger {
                Some(trigger) => self.locate(trigger).await?,
                None => None,
            };
            let window = self.viewport();
            bounds = geometry(Some(early), anchor, window);
            bounds["transient"] = json!(true);
        }
        self.record("in_window", Some(shown && bounds["inWindow"] == true), bounds.clone(), fixture_note);
        self.record("anchored", Some(shown && bounds["anchored"] == true), bounds.clone(), "");
        if self.has("no_layout_shift") {
            states.push(("open", self.layout(&entry.trigger).await?));
        }
        if !shown {
            // Names what did appear, so a stale locator is easy to spot.
            let appeared: Vec<String> = self
                .tree(false)
                .await?
                .0
                .iter()
                .map(Node::label)
                .filter(|label| !baseline.contains(label))
                .take(8)
                .collect();
            return Err(format!("{UNAVAILABLE}The surface did not become visible. New nodes: {appeared:?}"));
        }
        let mut closed_again: Option<Layout> = None;
        let mut pane_shift: Option<(bool, Value)> = None;

        if entry.setup.as_deref() == Some("settings-panes") {
            pane_shift = Some(self.settings_panes(&entry, &opened).await?);
        }
        if entry.setup.as_deref() == Some("sidebar") {
            let restore = entry.parts.get("restore").cloned().ok_or("No restore control mapped")?;
            let restored_loc = entry.parts.get("restored").cloned().ok_or("No restored surface mapped")?;
            if let Some(rail) = entry.parts.get("reveal_rail").cloned()
                && let Some(rect) = self.locate(&rail).await?
            {
                let (x, y) = rect.center();
                self.move_to(x, y).await?;
                self.pause(400).await;
            }
            self.wait_locator(&restore, 1000).await?;
            self.click(&restore, "left").await?;
            let restored = self.wait_locator(&restored_loc, 1800).await?.is_some();
            self.pause(340).await;
            closed_again = Some(self.layout(&entry.trigger).await?);
            self.capture("expanded-sidebar").await?;
            if !restored {
                self.record("opens", Some(false), json!({ "opened": opened, "restored": restored }), "");
            }
            let expanded = self.locate(&restored_loc).await?;
            let window = self.viewport();
            let sidebar = geometry(expanded, None, window);
            self.record("in_window", Some(bounds["inWindow"] == true && sidebar["inWindow"] == true),
                json!({ "rail": bounds, "sidebar": sidebar }), "");
        }
        if id == "panel.work" {
            closed_again = Some(self.work_panel(&entry, &opened, &bounds).await?);
        }
        if id == "heads-up" {
            if let Some(layout) = self.heads_up(&entry, &opened, fixture_note).await? {
                closed_again = Some(layout);
            }
        }
        if self.has("outside_click_closes") {
            let outcome = self.outside_click(&entry).await?;
            self.pause(200).await;
            self.capture("outside-click").await?;
            let closed = outcome.as_ref().map(|o| o["closed"] == true);
            let note = if outcome.is_some() { "" } else { "No neutral point outside the surface was available." };
            self.record("outside_click_closes", closed, outcome.unwrap_or(json!({})), note);
        }
        let mut reader = false;
        if id == "panel.files" {
            reader = self.files_reader(&entry, &opened, &bounds).await?;
        }
        if self.has("scroll_contained") && (id == "panel.files" || self.show(id).await?) {
            let mut scroll_entry = entry.clone();
            if reader {
                scroll_entry.surface = entry.parts.get("reader").cloned();
                scroll_entry.wheel = None;
            }
            let (pass, measured, note) = self.scroll_probe(&scroll_entry).await?;
            self.capture("wheel").await?;
            self.record("scroll_contained", pass, measured, note);
            if entry.lower {
                // The probe ends with downward wheels, so this is the pane's lower part.
                let lower = self.geometry(&entry).await?;
                self.capture("lower").await?;
                let previous = self.results.iter().find(|r| r.check == "in_window").map(|r| (r.result, r.measured.clone()));
                if let Some((result, top)) = previous {
                    let pass = result == "pass" && lower["inWindow"] == true;
                    self.record("in_window", Some(pass), json!({ "top": top, "lower": lower }), "");
                }
            }
        }
        if self.has("esc_closes") && id != "panel.work" && (id == "panel.files" || self.show(id).await?) {
            let subject = if id == "panel.files" {
                Entry { surface: entry.parts.get("reader").cloned(), ..Default::default() }
            } else {
                entry.clone()
            };
            if id != "panel.files" || reader {
                self.key("Escape").await?;
                let closed = self.wait_hidden(&subject, 750).await?;
                let tree = self.tree(false).await?;
                let focus = tree.focused();
                let target = entry.parts.get("focus").or(entry.trigger.as_ref());
                let on_trigger = focus.zip(target).is_some_and(|(f, t)| tree.matches(f, t));
                self.pause(340).await;
                self.capture("escape").await?;
                self.record("esc_closes", Some(closed), json!({ "closed": closed }), "");
                self.record("focus_returns", Some(closed && on_trigger),
                    json!({ "active": focus.map(|f| tree.0[f].label()), "onTrigger": on_trigger }), "");
                if self.has("no_layout_shift") && closed {
                    closed_again = Some(self.layout(&entry.trigger).await?);
                }
            } else {
                self.record("esc_closes", None, json!({}), "The changed-file reader could not be opened.");
            }
        }
        if self.has("trigger_toggles") && self.show(id).await? {
            // Some triggers are renamed while open (Show more becomes Show less).
            let toggle = entry.parts.get("toggle").or(entry.trigger.as_ref()).cloned().ok_or("No trigger")?;
            self.click(&toggle, "left").await?;
            let closed = self.wait_hidden(&entry, 750).await?;
            self.pause(340).await;
            self.capture("trigger-again").await?;
            self.record("trigger_toggles", Some(closed), json!({ "closed": closed }), "");
            if self.has("no_layout_shift") && closed_again.is_none() && closed {
                closed_again = Some(self.layout(&entry.trigger).await?);
            }
        }
        if self.has("keyboard_nav") && self.show(id).await? {
            let (pass, measured, note) = self.keyboard_probe(&entry).await?;
            self.capture("keyboard").await?;
            self.record("keyboard_nav", pass, measured, note);
            self.settle_after_keyboard().await?;
        }
        if self.has("single_instance") && self.show(id).await? {
            let other_id = entry.other.clone().ok_or("No other surface mapped")?;
            let other = self.entry(&other_id);
            let _ = self.open(&other_id).await?;
            let first_open = self.visible(&entry).await?;
            let second_open = self.visible(&other).await?;
            self.capture("another-surface").await?;
            self.record("single_instance", Some(!first_open && second_open),
                json!({ "firstOpen": first_open, "secondOpen": second_open, "second": other_id }), "");
            if second_open {
                self.key("Escape").await?;
                self.pause(400).await;
            }
        }
        if self.has("no_layout_shift") {
            if closed_again.is_none()
                && let Some(ms) = entry.auto_close_ms
                && self.wait_hidden(&entry, ms).await?
            {
                self.pause(200).await;
                closed_again = Some(self.layout(&entry.trigger).await?);
            }
            if closed_again.is_none()
                && let Some(back) = entry.parts.get("back").cloned()
            {
                self.click(&back, "left").await?;
                self.pause(450).await;
                closed_again = Some(self.layout(&entry.trigger).await?);
                self.capture("back").await?;
            }
            if closed_again.is_none() && !self.visible(&entry).await? && entry.setup.as_deref() != Some("sidebar") {
                closed_again = Some(self.layout(&entry.trigger).await?);
            }
            if closed_again.is_none() && self.visible(&entry).await? && entry.setup.as_deref() != Some("sidebar") {
                if entry.setup.as_deref() == Some("settings-panes") {
                    self.key("Escape").await?;
                } else {
                    self.outside_click(&entry).await?;
                }
                if self.wait_hidden(&entry, 750).await? {
                    self.pause(340).await;
                    closed_again = Some(self.layout(&entry.trigger).await?);
                }
                self.capture("closed-again").await?;
            }
            match closed_again {
                Some(layout) => {
                    states.push(("closedAgain", layout));
                    let (stable, mut measured) = layout_result(&states);
                    let pane_ok = pane_shift.as_ref().is_none_or(|(ok, _)| *ok);
                    if let Some((_, panes)) = pane_shift {
                        measured["panes"] = panes;
                    }
                    self.record("no_layout_shift", Some(stable && pane_ok), measured, "");
                }
                None => {
                    let (_, measured) = layout_result(&states);
                    self.record("no_layout_shift", None, measured, "Could not reach the final closed state.");
                }
            }
        }
        if self.has("survives_resize") && self.show(id).await? {
            let before = self.geometry(&entry).await?;
            let (vw, vh) = self.viewport();
            let mut target = ((vw - 300.).max(360.), (vh - 180.).max(320.));
            if target == (vw, vh) {
                target.0 += 300.;
            }
            self.resize(target.0, target.1).await?;
            let closed = !self.visible(&entry).await?;
            let after = self.geometry(&entry).await?;
            self.capture("resized").await?;
            let anchored = !self.has("anchored") || after["anchored"] == true;
            let window = self.viewport();
            self.record("survives_resize", Some(closed || (after["inWindow"] == true && anchored)),
                json!({ "size": { "width": target.0, "height": target.1 }, "actual": { "width": window.0, "height": window.1 },
                    "closed": closed, "before": before, "after": after }), "");
            let (w, h) = self.size;
            self.resize(w, h).await?;
        }
        match id {
            "composer.image-draw" => self.draw_and_save(&entry).await?,
            "viewer.sent-image" => self.viewer_resolution(id).await?,
            _ => {}
        }
        Ok(())
    }

    async fn point(&mut self, loc: &Locator, at: Option<[f32; 2]>) -> Result<(f32, f32)> {
        let rect = self.wait_locator(loc, 1500).await?.ok_or_else(|| format!("Element not found: {loc:?}"))?;
        let [fx, fy] = at.unwrap_or([0.5, 0.5]);
        Ok((rect.x + rect.width * fx, rect.y + rect.height * fy))
    }

    async fn capture_states(&mut self, names: &[String], entry: &Entry) -> Result {
        self.run_steps(&entry.steps).await?;
        for name in names {
            let mut state = json!({ "result": "na" });
            match entry.states.get(name) {
                Some(driver) if driver.na.is_none() => {
                    match self.capture_state(name, driver, entry).await {
                        Ok(measured) => {
                            if let Some(check) = &driver.check {
                                if check == "opens" {
                                    let ms = measured["openMs"].as_u64();
                                    self.record(check, ms.map(|ms| ms <= 500), json!({ "shown": true, "ms": ms }), "");
                                } else {
                                    self.record(check, Some(true), measured.clone(), "");
                                }
                            }
                            state = measured;
                        }
                        Err(error) => {
                            let unavailable = error.starts_with(UNAVAILABLE);
                            if let Some(check) = &driver.check {
                                self.record(check, (!unavailable).then_some(false), json!({ "state": name }), error.clone());
                            }
                            if unavailable {
                                state["note"] = json!("unreachable-readonly");
                                state["reason"] = json!(error.trim_start_matches(UNAVAILABLE));
                            } else {
                                state["result"] = json!("fail");
                                state["note"] = json!(error);
                            }
                            if std::env::var_os("TARCSWEB_BEHAVE_DUMP").is_some()
                                && let Ok(tree) = self.call(json!({ "op": "tree", "skip": [] })).await
                            {
                                let file = format!("{}-error-{}-{}-tree.json", self.id, self.captures.len(), self.attempt);
                                fs::write(self.out.join(file), tree.to_string()).map_err(|e| e.to_string())?;
                            }
                        }
                    }
                }
                Some(driver) => {
                    state["note"] = json!("unreachable-readonly");
                    state["reason"] = json!(driver.na);
                }
                None => state["note"] = json!("No native state driver is mapped."),
            }
            state["id"] = json!(self.id);
            state["state"] = json!(name);
            state["attempt"] = json!(self.attempt);
            self.captures.push(state);
        }
        let primary = self.captures.iter().find(|row| row["measured"].is_object() && row["state"].as_str()
            .and_then(|state| entry.states.get(state)).is_some_and(|driver| driver.primary))
            .or_else(|| self.captures.iter().find(|row| row["measured"].is_object()))
            .cloned();
        if let Some(primary) = primary {
            self.shot = primary["shot"].as_str().map(str::to_owned);
            let measured = &primary["measured"];
            let clipped = self.captures.iter().any(|row| row["measured"]["inWindow"] == false);
            self.record("in_window", Some(!clipped), measured.clone(), "");
            let has_font = measured["fontSize"].is_number();
            let note = if has_font { "" } else { "The surface has no mapped main-text font size." };
            self.record("box", has_font.then_some(true), json!({
                "width": measured["width"], "height": measured["height"],
                "fontSize": measured["fontSize"], "fontSizeSource": measured["fontSizeSource"],
            }), note);
            if let Some(anchor) = primary.get("anchor") {
                self.record("anchored", anchor["anchored"].as_bool(), anchor.clone(), "");
            }
        } else {
            for key in ["in_window", "box"] {
                let reason = self.unmeasured_reason(key);
                self.record(key, None, json!({}), reason);
            }
        }
        if let Some(behavior) = &entry.behavior {
            let outcome = self.probe_behavior(entry, behavior).await;
            if let Err(error) = outcome {
                eprintln!("behave: {} behavior probe: {error}", self.id);
            }
        }
        if let Some(probe) = &entry.probe
            && let Some(base) = self.map.get(probe).cloned()
        {
            let asserts = std::mem::take(&mut self.asserts);
            self.asserts = asserts.iter().filter(|check| {
                !matches!(check.as_str(), "box" | "in_window" | "no_crash")
            }).cloned().collect();
            let outcome = match self.reset(base.setup.clone()).await {
                Ok(()) => self.flow(probe, base).await,
                Err(error) => Err(error),
            };
            if let Err(error) = outcome {
                eprintln!("behave: {probe} probe: {error}");
            }
            self.asserts = asserts;
        }
        Ok(())
    }

    fn unmeasured_reason(&self, key: &str) -> String {
        if !self.captures.iter().any(|row| row["measured"].is_object()) {
            if let Some(note) = self.captures.iter().find(|row| row["result"] == "fail")
                .and_then(|row| row["note"].as_str())
            {
                return format!("Capture failed: {note}");
            }
            if let Some(reason) = self.captures.iter().find_map(|row| row["reason"].as_str()) {
                return reason.to_owned();
            }
            return "The verified state has no visible native surface to measure.".into();
        }
        match key {
            "single_instance" => "No second independently openable native surface is mapped.",
            "trigger_toggles" => "The native surface has no mapped toggle while open.",
            "keyboard_nav" => "No safe native keyboard-activation target is mapped.",
            "focus_returns" => "The native close path has no mapped accessible focus destination.",
            "no_layout_shift" => "The native trigger is not mapped in both the open and closed layouts.",
            _ => "The native state has no mapped control for this interaction.",
        }.into()
    }

    async fn probe_behavior(&mut self, entry: &Entry, behavior: &BehaviorProbe) -> Result {
        self.reset(entry.setup.clone()).await?;
        self.reveal_row(entry.row.clone()).await?;
        self.run_steps(&entry.steps).await?;
        let probe = Entry {
            trigger: behavior.trigger.clone().or_else(|| entry.trigger.clone()),
            surface: Some(behavior.surface.clone()),
            rows: behavior.rows.clone(),
            avoid: behavior.avoid.clone(),
            ..Default::default()
        };
        let closed = self.layout(&probe.trigger).await?;
        let hovered = if let Some(trigger) = &probe.trigger && let Some(rect) = self.locate(trigger).await? {
            let (x, y) = rect.center();
            self.move_to(x, y).await?;
            self.pause(340).await;
            self.layout(&probe.trigger).await?
        } else {
            Vec::new()
        };
        if !self.show_behavior(behavior, &probe).await? {
            return Ok(());
        }
        let opened = self.layout(&probe.trigger).await?;
        if self.has("outside_click_closes") && let Some(result) = self.outside_click(&probe).await? {
            self.record("outside_click_closes", result["closed"].as_bool(), result, "");
        }
        if (self.has("esc_closes") || self.has("focus_returns") || self.has("no_layout_shift"))
            && self.show_behavior(behavior, &probe).await?
        {
            self.key("Escape").await?;
            let gone = self.wait_hidden(&probe, 750).await?;
            self.record("esc_closes", Some(gone), json!({ "closed": gone }), "");
            if let Some(trigger) = &probe.trigger && self.has("focus_returns") {
                let tree = self.tree(false).await?;
                let focused = tree.focused();
                self.record("focus_returns", Some(gone && focused.is_some_and(|i| tree.matches(i, trigger))),
                    json!({ "focused": focused.map(|i| tree.0[i].label()) }), "");
            }
            if gone && self.has("no_layout_shift") && !closed.is_empty() && !opened.is_empty() {
                self.pause(340).await;
                let again = self.layout(&probe.trigger).await?;
                let (stable, measured) = layout_result(&[("closed", closed), ("hover", hovered), ("open", opened), ("closedAgain", again)]);
                self.record("no_layout_shift", Some(stable), measured, "");
            }
        }
        if let Some(toggle) = &behavior.toggle
            && self.has("trigger_toggles")
            && self.show_behavior(behavior, &probe).await?
        {
            self.click(toggle, "left").await?;
            let gone = self.wait_hidden(&probe, 750).await?;
            self.record("trigger_toggles", Some(gone), json!({ "closed": gone }), "");
        }
        if let Some(other) = &behavior.other
            && self.has("single_instance")
            && self.show_behavior(behavior, &probe).await?
        {
            let second = self.open(other).await?;
            let first_open = self.visible(&probe).await?;
            let opened = second["present"] == true;
            self.record("single_instance", opened.then_some(!first_open),
                json!({ "firstOpen": first_open, "second": second }),
                if opened { "" } else { "The mapped second surface did not open." });
            let other_entry = self.entry(other);
            if self.visible(&other_entry).await? {
                self.key("Escape").await?;
            }
        }
        if !behavior.rows.is_empty() && self.has("keyboard_nav") && self.show_behavior(behavior, &probe).await? {
            let (pass, measured, note) = self.keyboard_probe(&probe).await?;
            self.record("keyboard_nav", pass, measured, note);
        }
        Ok(())
    }

    async fn show_behavior(&mut self, behavior: &BehaviorProbe, probe: &Entry) -> Result<bool> {
        if !self.visible(probe).await? {
            self.run_steps(&behavior.steps).await?;
        }
        self.wait_visible(probe, 750).await
    }

    async fn capture_state(&mut self, name: &str, driver: &CaptureState, entry: &Entry) -> Result<Value> {
        self.last_action = None;
        self.run_steps(&driver.steps).await?;
        if let Some(shows) = &driver.shows
            && self.wait_locator(shows, 900).await?.is_none()
        {
            return Err(format!("Expected element: {shows:?}"));
        }
        if let Some(absent) = &driver.absent
            && !self.wait_locator_gone(absent, 900).await?
        {
            return Err(format!("Expected element to disappear: {absent:?}"));
        }
        if let Some(focus) = &driver.focus {
            let tree = self.tree(false).await?;
            if !tree.focused().is_some_and(|index| tree.matches(index, focus)) {
                return Err(format!("Expected focus on {focus:?}"));
            }
        }
        if let Some(want) = &driver.clipboard
            && !self.with_window(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))?
                .is_some_and(|text| text.contains(want.as_str()))
        {
            return Err("Clipboard did not contain the expected fixture text".into());
        }
        let surface = driver.surface.as_ref().or(entry.surface.as_ref());
        let rect = match surface {
            Some(loc) => Some(self.wait_locator(loc, 1200).await?
                .ok_or_else(|| format!("Surface not found: {loc:?}"))?),
            None if driver.absent.is_some() => None,
            None => return Err("No surface mapped for this state".into()),
        };
        let open_ms = self.last_action
            .filter(|_| driver.check.as_deref() == Some("opens"))
            .map(|at| at.elapsed().as_millis() as u64);
        let lower = name.to_ascii_lowercase();
        let slug = lower.split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|piece| !piece.is_empty()).collect::<Vec<_>>().join("-");
        let suffix = if self.attempt == 2 { "-retry" } else { "" };
        let stem = format!("{}-{slug}{suffix}", self.id);
        let file = format!("{stem}.png");
        let path = self.out.join(&file);
        let dump = std::env::var_os("TARCSWEB_BEHAVE_DUMP").is_some();
        if dump {
            let tree = self.call(json!({ "op": "tree", "skip": [] })).await?;
            fs::write(self.out.join(format!("{stem}-tree.json")), tree.to_string()).map_err(|e| e.to_string())?;
        }
        self.capture_to(&path).await?;
        self.shot = Some(file.clone());
        let mut measured = json!({ "state": name, "result": "pass", "shot": file, "note": "" });
        if let Some(ms) = open_ms {
            measured["openMs"] = json!(ms);
        }
        if let Some(rect) = rect {
            let anchor = if self.has("anchored") {
                match &entry.trigger {
                    Some(trigger) => self.locate(trigger).await?,
                    None => None,
                }
            } else {
                None
            };
            let area = geometry(Some(rect), anchor, self.viewport());
            if anchor.is_some() {
                measured["anchor"] = area.clone();
            }
            let crop = format!("{stem}-crop.png");
            let crop_path = self.out.join(&crop);
            let cropped = self.cx.background_executor().spawn(async move {
                let image = image::open(path).map_err(|e| e.to_string())?;
                let (left, top) = (rect.x.floor().max(0.) as u32, rect.y.floor().max(0.) as u32);
                let right = rect.right().ceil().min(image.width() as f32) as u32;
                let bottom = rect.bottom().ceil().min(image.height() as f32) as u32;
                if right <= left || bottom <= top {
                    return Ok(false);
                }
                image.crop_imm(left, top, right - left, bottom - top).save(crop_path).map_err(|e| e.to_string())?;
                Ok::<_, String>(true)
            }).await?;
            let font_size = match driver.font_size.or(entry.font_size) {
                Some(CaptureFont::Fixed(px)) => Some(px),
                Some(CaptureFont::Theme(role)) => {
                    use crate::theme::TypeRole;
                    let role = match role {
                        ThemeFont::Caption => TypeRole::Caption,
                        ThemeFont::Meta => TypeRole::Meta,
                        ThemeFont::Ui => TypeRole::Ui,
                        ThemeFont::Body => TypeRole::Body,
                    };
                    Some(self.access(|app, _, _| f32::from(app.text_scale.size(role)))?)
                }
                None => None,
            };
            if cropped {
                measured["crop"] = json!(crop);
            } else {
                measured["result"] = json!("fail");
                measured["note"] = json!("The surface has no visible portion to crop.");
            }
            measured["measured"] = json!({
                "x": round(rect.x), "y": round(rect.y), "inWindow": area["inWindow"],
                "width": round(rect.width), "height": round(rect.height),
                "fontSize": font_size,
                "fontSizeSource": font_size.map(|_| "native render style"),
            });
            if font_size.is_none() {
                measured["measured"]["fontSizeNote"] = json!("The native accessibility tree does not expose font size for this surface.");
            }
        }
        Ok(measured)
    }

    /// Runs a scripted scenario; each assertion passes when every expectation tagged with it held.
    async fn run_steps(&mut self, steps: &[Step]) -> Result {
        let mut outcome: Vec<(String, bool, Value)> = Vec::new();
        let mut last_find: Option<(usize, usize)> = None;
        // A sentinel, so a clipboard check never passes on text an earlier scenario left there.
        if steps.iter().any(|step| !step.clipboard.is_empty()) {
            self.with_window(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("behave-sentinel".into())))?;
        }
        for (n, step) in steps.iter().enumerate() {
            match step.act.as_str() {
                "focus" => {
                    // AT-SPI focus, the way a screen reader or a Tab press lands on a control.
                    let loc = step.on.clone().ok_or("focus needs `on`")?;
                    self.wait_locator(&loc, 1500).await?;
                    let tree = self.tree(false).await?;
                    let index = tree.find(&loc).ok_or_else(|| format!("Element not found: {loc:?}"))?;
                    let path = tree.0[index].path.clone();
                    self.call(json!({ "op": "focus", "path": path })).await?;
                }
                "click" | "right" => {
                    let loc = step.on.clone().ok_or("click needs `on`")?;
                    let (x, y) = self.point(&loc, step.at).await?;
                    self.click_at(x, y, if step.act == "right" { "right" } else { "left" }).await?;
                }
                "neutral" => {
                    let (width, height) = self.viewport();
                    self.move_to(width * 0.3, height * 0.5).await?;
                }
                "resize" => {
                    let [width, height] = step.at.ok_or("resize needs viewport width and height in `at`")?;
                    self.resize(width, height).await?;
                }
                "hover" => {
                    let loc = step.on.clone().ok_or("hover needs `on`")?;
                    let (x, y) = self.point(&loc, step.at).await?;
                    self.move_to(x, y).await?;
                }
                "key" => self.key(step.key.as_deref().unwrap_or("Escape")).await?,
                "type" => {
                    self.call(json!({ "op": "type", "text": step.text.clone().unwrap_or_default() })).await?;
                }
                "wheel" => {
                    let loc = step.on.clone().unwrap_or(Locator { role: Some("log".into()), ..Default::default() });
                    let (x, y) = self.point(&loc, step.at).await?;
                    self.wheel(x, y, step.notches).await?;
                }
                "drag" | "pointer-drag" => {
                    let from = self.point(&step.on.clone().ok_or("drag needs `on`")?, step.at).await?;
                    let to = self.point(&step.to.clone().ok_or("drag needs `to`")?, step.to_at).await?;
                    if step.act == "pointer-drag" {
                        let (x, y) = self.to_output(from.0, from.1);
                        let (tx, ty) = self.to_output(to.0, to.1);
                        self.call(json!({ "op": "drag", "x": x, "y": y, "tx": tx, "ty": ty })).await?;
                    } else {
                        self.drag(from, to, true).await?;
                    }
                }
                "middle" => {
                    let loc = step.on.as_ref().ok_or("middle needs a scratch tab")?;
                    let target = loc.name.clone().ok_or("middle needs a named scratch tab")?;
                    if !self.access(|app, _, _| app.store.roster.iter().any(|row| {
                        row.name == target && row.cwd.ends_with("/gpui-scratch")
                    }))? || !guard().is_some_and(|g| !g.scratch_writes) {
                        return Err("Middle click requires a scratch tab and blocked writes".into());
                    }
                    let (x, y) = self.point(loc, step.at).await?;
                    let (x, y) = self.to_output(x, y);
                    let status = std::process::Command::new("python")
                        .args(["-c", "import os,sys; sys.path.insert(0,os.environ['BEHAVE_KWIN_MCP']); from kwin_mcp.input import InputBackend, MouseButton; InputBackend(os.environ['DBUS_SESSION_BUS_ADDRESS']).mouse_click(int(sys.argv[1]),int(sys.argv[2]),MouseButton.MIDDLE)"])
                        .args([x.to_string(), y.to_string()])
                        .status().map_err(|error| error.to_string())?;
                    if !status.success() {
                        return Err("Nested KWin middle click failed".into());
                    }
                }
                "fixture" => self.fixture(step.text.as_deref().unwrap_or_default()).await?,
                // Another session by id, or back to the scenario's session without one.
                "switch" => match step.text.as_deref() {
                    Some(id) => {
                        if !self.switch_to(id).await? {
                            return Err(format!("{UNAVAILABLE}Could not switch to {id}"));
                        }
                    }
                    None => {
                        let id = self.session.clone().unwrap_or_default();
                        self.switch_to(&id).await?;
                    }
                },
                "wait" => {}
                other => return Err(format!("Unknown step {other}")),
            }
            self.last_action = Some(Instant::now());
            self.pause(step.ms.max(350)).await;
            let Some(check) = step.check.clone() else { continue };
            let mut measured = serde_json::Map::new();
            let mut pass = true;
            if let Some(loc) = &step.shows {
                let rect = self.wait_locator(loc, 900).await?;
                let (w, h) = self.viewport();
                let inside = rect.is_some_and(|r| r.x >= -1. && r.y >= -1. && r.right() <= w + 1. && r.bottom() <= h + 1.);
                measured.insert("shows".into(), json!({ "box": rect, "inWindow": inside }));
                pass &= rect.is_some();
                if self.has("in_window") {
                    self.record("in_window", Some(inside), json!({ "box": rect }), "");
                }
            }
            if let Some(loc) = &step.hides {
                let gone = self.wait_locator_gone(loc, 900).await?;
                measured.insert("hides".into(), json!(gone));
                pass &= gone;
            }
            if let Some(reference) = step.before.as_ref().or(step.indent_from.as_ref()) {
                let subject = step.shows.as_ref().ok_or("Geometry check needs `shows`")?;
                let tree = self.tree(false).await?;
                let offsets = tree.rect(subject).zip(tree.rect(reference));
                let relative = offsets.is_some_and(|(a, b)| {
                    if step.before.is_some() { a.x < b.x } else { a.x >= b.x + 12. }
                });
                measured.insert("relative".into(), json!(offsets));
                pass &= relative;
            }
            if let Some(expected) = step.tab_count {
                let count = self.tree(false).await?.0.iter().filter(|node| {
                    node.role == "page tab" && node.name.starts_with("Dock fixture ") && node.rect().is_some()
                }).count();
                measured.insert("tab_count".into(), json!(count));
                pass &= count == expected;
            }
            if let Some(kind) = &step.request {
                let found = guard().is_some_and(|g| g.dropped.iter().any(|row| {
                    row["scenario"] == self.id && row["type"] == kind.as_str()
                        && (kind != "close" || row["scratch"] == true)
                }));
                measured.insert("blocked_request".into(), json!(found));
                pass &= found;
            }
            if let Some(loc) = &step.focus {
                let tree = self.tree(false).await?;
                let focus = tree.focused();
                let on = focus.is_some_and(|f| tree.matches(f, loc));
                measured.insert("focused".into(), json!(focus.map(|f| tree.0[f].label())));
                pass &= on;
            }
            if !step.clipboard.is_empty() {
                let text = self.with_window(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))?;
                let ok = text.as_deref().is_some_and(|text| step.clipboard.iter().all(|want| text.contains(want.as_str())));
                measured.insert("clipboard".into(), json!(text.map(|t| t.chars().take(1200).collect::<String>())));
                pass &= ok;
            }
            if let Some(want) = &step.composer {
                let text = self.access(|app, _, cx| app.composer.read(cx).value().to_string())?;
                let ok = text.contains(want.as_str());
                measured.insert("composer".into(), json!(text.chars().take(160).collect::<String>()));
                pass &= ok;
            }
            if let Some(delta) = step.find {
                // `find` is the expected move from the last observed match, wrapping like Enter does.
                let at = self.access(|app, _, _| app.conversation_find_position())?;
                let expected = match (last_find, at) {
                    (Some((from, _)), Some((_, count))) if delta != 0 => {
                        Some(((from as i64 - 1 + delta).rem_euclid(count as i64) + 1) as usize)
                    }
                    _ => at.map(|(selected, _)| selected),
                };
                measured.insert("find".into(), json!({ "at": at, "expected": expected }));
                pass &= at.is_some_and(|(selected, count)| count > 1 && Some(selected) == expected);
                last_find = at;
            }
            if let Some(tag) = &step.tag {
                pass &= self.tags()?.contains(&tag.as_str());
            }
            if let Some(tag) = &step.no_tag {
                pass &= !self.tags()?.contains(&tag.as_str());
            }
            let shot = self.capture(&format!("step{n}")).await?;
            if std::env::var_os("TARCSWEB_BEHAVE_DUMP").is_some() {
                let tree = self.call(json!({ "op": "tree", "skip": [] })).await?;
                let _ = fs::write(self.out.join(format!("{}-step{n}-tree.json", self.id)), tree.to_string());
            }
            measured.insert("step".into(), json!(n));
            measured.insert("shot".into(), json!(shot));
            outcome.push((check, pass, Value::Object(measured)));
        }
        let mut checks: Vec<String> = outcome.iter().map(|(c, _, _)| c.clone()).collect();
        checks.dedup();
        for check in checks {
            let rows: Vec<&(String, bool, Value)> = outcome.iter().filter(|(c, _, _)| *c == check).collect();
            let pass = rows.iter().all(|(_, ok, _)| *ok);
            let measured: Vec<Value> = rows.iter().map(|(_, _, m)| m.clone()).collect();
            self.record(&check, Some(pass), json!(measured), "");
        }
        Ok(())
    }

    async fn drag(&mut self, from: (f32, f32), to: (f32, f32), release: bool) -> Result {
        use gpui::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, PlatformInput, point};
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        self.with_window(move |window, cx| {
            window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
                position: at(from), pressed_button: None, modifiers: Modifiers::default(),
            }), cx);
            window.dispatch_event(PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left, position: at(from), modifiers: Modifiers::default(),
                click_count: 1, first_mouse: false,
            }), cx);
        })?;
        for i in 1..=8 {
            let t = i as f32 / 8.;
            let p = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            self.pause(16).await;
            self.with_window(move |window, cx| {
                window.dispatch_event(PlatformInput::MouseMove(MouseMoveEvent {
                    position: at(p), pressed_button: Some(MouseButton::Left), modifiers: Modifiers::default(),
                }), cx);
            })?;
        }
        if release {
            self.release_drag(to)?;
        }
        Ok(())
    }

    fn release_drag(&mut self, (x, y): (f32, f32)) -> Result {
        use gpui::{Modifiers, MouseButton, MouseUpEvent, PlatformInput, point};
        self.with_window(move |window, cx| {
            window.dispatch_event(PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left, position: point(px(x), px(y)), modifiers: Modifiers::default(), click_count: 1,
            }), cx);
        })
    }

    async fn sidebar_resize(&mut self, entry: &Entry) -> Result {
        let sidebar = entry.surface.as_ref().ok_or("Missing sidebar surface")?;
        let separator = entry.trigger.as_ref().ok_or("Missing sidebar separator")?;
        let before = self.locate(sidebar).await?.ok_or("Sidebar not found")?;
        let capture = CaptureState { surface: Some(sidebar.clone()), ..Default::default() };
        if let Ok(expected) = std::env::var("TARCSWEB_BEHAVE_RELAUNCHED_WIDTH") {
            let expected: f32 = expected.parse().map_err(|_| "Invalid relaunch width")?;
            let mut row = self.capture_state("relaunched", &capture, entry).await?;
            row["id"] = json!(self.id);
            row["attempt"] = json!(self.attempt);
            self.captures.push(row);
            self.record("width_persists", Some((before.width - expected).abs() <= 1.),
                json!({ "expected": expected, "relaunched": before.width }), "");
            return Ok(());
        }
        for state in ["initial", "held", "cancelled", "committed"] {
            match state {
                "held" => {
                    let from = self.point(separator, None).await?;
                    self.drag(from, (from.0 + 40., from.1), false).await?;
                }
                "cancelled" => {
                    self.key("Escape").await?;
                    self.pause(180).await;
                    self.release_drag((before.right() + 40., before.center().1))?;
                }
                "committed" => {
                    let from = self.point(separator, None).await?;
                    self.drag(from, (from.0 + 40., from.1), true).await?;
                }
                _ => {}
            }
            self.pause(200).await;
            let mut row = self.capture_state(state, &capture, entry).await?;
            row["id"] = json!(self.id);
            row["state"] = json!(state);
            row["attempt"] = json!(self.attempt);
            self.captures.push(row);
        }
        let width = |i: usize| self.captures[i]["measured"]["width"].as_f64().unwrap_or(0.);
        let initial = width(0);
        let held = width(1);
        let cancelled = width(2);
        let committed = width(3);
        self.record("resizes_while_held", Some(held - initial >= 20.), json!({ "initial": initial, "held": held }), "");
        self.record("escape_restores_width", Some((cancelled - initial).abs() <= 1.),
            json!({ "initial": initial, "cancelled": cancelled }), "");
        self.record("in_window", Some(self.captures.iter().all(|row| row["measured"]["inWindow"] == true)), json!({}), "");
        let child_folder = format!("sidebar-relaunch-{}", self.attempt);
        let child_out = self.out.join(&child_folder);
        let child_report = child_out.join("report.json");
        let binary = std::env::current_exe().map_err(|error| error.to_string())?;
        let result = self.cx.background_executor().spawn(async move {
            let output = std::process::Command::new("timeout")
                .arg("35").arg(binary)
                .env("TARCSWEB_BEHAVE_RELAUNCHED_WIDTH", committed.to_string())
                .env("TARCSWEB_BEHAVE_OUT", child_out)
                .output().map_err(|error| error.to_string())?;
            if !output.status.success() {
                return Err(format!("Sidebar relaunch exited with {}", output.status));
            }
            let data = fs::read(child_report).map_err(|error| error.to_string())?;
            serde_json::from_slice::<Value>(&data).map_err(|error| error.to_string())
        }).await?;
        let row = result["results"].as_array().and_then(|rows| rows.iter().find(|row| row["assert"] == "width_persists"))
            .ok_or("Missing sidebar relaunch measurement")?;
        if let Some(mut state) = result["captures"].as_array().and_then(|rows| rows.last()).cloned() {
            state["attempt"] = json!(self.attempt);
            for field in ["shot", "crop"] {
                if let Some(file) = state[field].as_str() {
                    state[field] = json!(format!("{child_folder}/{file}"));
                }
            }
            self.captures.push(state);
        }
        self.record("width_persists", Some(committed - initial >= 20. && row["result"] == "pass"),
            json!({ "initial": initial, "committed": committed, "relaunched": row["measured"]["relaunched"] }), "");
        Ok(())
    }

    async fn settle_after_keyboard(&mut self) -> Result {
        // Enter may open a dialog, an editor or another session; return to the starting state.
        self.select_session().await?;
        self.key("Escape").await?;
        self.pause(250).await;
        self.access(|app, window, cx| {
            app.close_chrome_menu(window, cx);
            app.dismiss_composer_overlay(cx);
            window.close_all_dialogs(cx);
            cx.notify();
        })?;
        self.pause(250).await;
        self.select_session().await?;
        self.clear_composer().await
    }

    async fn settings_panes(&mut self, entry: &Entry, opened: &Value) -> Result<(bool, Value)> {
        let tabs = entry.parts.get("tab").cloned().ok_or("No pane tab mapped")?;
        let first = Locator { nth: 0, ..tabs.clone() };
        let tree = self.tree(false).await?;
        let count = (0..tree.0.len()).filter(|&i| tree.matches(i, &tabs) && tree.0[i].ext.is_some()).count();
        let mut nav: Vec<(String, Layout)> = vec![("initial".into(), layout_of(&tree, &first, &mut None, None))];
        let mut visited = Vec::new();
        for index in 0..count {
            let tab = Locator { nth: index, ..tabs.clone() };
            let tree = self.tree(false).await?;
            let Some(i) = tree.find(&tab) else { continue };
            let name = tree.0[i].name.clone();
            self.click(&tab, "left").await?;
            self.pause(340).await;
            let tree = self.tree(false).await?;
            let pane = Locator { role: Some("scroll pane".into()), name: Some(name.clone()), ..Default::default() };
            let active = tree.find(&pane).is_some();
            let window = self.viewport();
            let bounds = geometry(entry.surface.as_ref().and_then(|s| tree.rect(s)), None, window);
            visited.push(json!({ "tab": name, "active": active, "bounds": bounds }));
            nav.push((name.clone(), layout_of(&tree, &first, &mut None, None)));
            self.capture(&format!("pane-{}", name.to_lowercase().replace(|c: char| !c.is_alphanumeric(), "-"))).await?;
        }
        let in_window = !visited.is_empty() && visited.iter().all(|v| v["bounds"]["inWindow"] == true);
        self.record("in_window", Some(in_window), json!({ "visited": visited }), "");
        if visited.iter().any(|v| v["active"] != true) {
            self.record("opens", Some(false), json!({ "opened": opened, "visited": visited }),
                "One or more pane clicks did not show their pane.");
        }
        let states: Vec<(&str, Layout)> = nav.iter().map(|(n, l)| (n.as_str(), l.clone())).collect();
        Ok(layout_result(&states))
    }

    async fn work_panel(&mut self, entry: &Entry, opened: &Value, bounds: &Value) -> Result<Layout> {
        let part = |name: &str| entry.parts.get(name).cloned().ok_or(format!("No {name} control mapped"));
        self.click(&part("expand")?, "left").await?;
        let mut expanded = false;
        for _ in 0..40 {
            if self.access(|app, _, _| app.panel_ui.expanded)? {
                expanded = true;
                break;
            }
            self.pause(45).await;
        }
        self.pause(500).await;
        let full = self.geometry(entry).await?;
        self.capture("fullscreen").await?;
        self.key("Escape").await?;
        self.pause(500).await;
        let left_fullscreen = !self.access(|app, _, _| app.panel_ui.expanded)?;
        self.capture("escape-fullscreen").await?;
        let card_closed = !self.visible(entry).await?;
        self.record("esc_closes", Some(expanded && card_closed),
            json!({ "expanded": expanded, "leftFullscreen": left_fullscreen, "cardClosed": card_closed }),
            if left_fullscreen && !card_closed { "Escape exits full screen and keeps the card open." } else { "" });
        if !card_closed {
            self.click(&part("minimize")?, "left").await?;
        }
        let minimized = self.wait_locator(entry.trigger.as_ref().ok_or("No trigger")?, 1800).await?.is_some();
        self.pause(340).await;
        let layout = self.layout(&entry.trigger).await?;
        self.capture("minimized").await?;
        self.click(entry.trigger.as_ref().ok_or("No trigger")?, "left").await?;
        let restored = self.wait_visible(entry, 1800).await?;
        self.pause(340).await;
        self.capture("restored").await?;
        let restored_bounds = self.geometry(entry).await?;
        self.record("opens", Some(opened["shown"] == true && expanded && minimized && restored),
            json!({ "opened": opened, "expanded": expanded, "minimized": minimized, "restored": restored }), "");
        self.record("in_window",
            Some(bounds["inWindow"] == true && full["inWindow"] == true && restored_bounds["inWindow"] == true),
            json!({ "open": bounds, "full": full, "restored": restored_bounds }), "");
        Ok(layout)
    }

    async fn heads_up(&mut self, entry: &Entry, opened: &Value, note: &str) -> Result<Option<Layout>> {
        let dismiss = entry.parts.get("dismiss").cloned().ok_or("No dismiss control mapped")?;
        if self.locate(&dismiss).await?.is_none()
            && let Some(badge) = entry.parts.get("badge").cloned()
            && self.locate(&badge).await?.is_some()
        {
            self.click(&badge, "left").await?;
            self.pause(340).await;
            self.capture("heads-up-list").await?;
        }
        if self.wait_locator(&dismiss, 700).await?.is_none() {
            self.record("opens", Some(false), opened.clone(), "The fixture row had no visible Dismiss control.");
            return Ok(None);
        }
        self.click(&dismiss, "left").await?;
        let dismissed = self.wait_locator_gone(&dismiss, 750).await?;
        self.pause(340).await;
        let layout = self.layout(&entry.trigger).await?;
        self.capture("dismissed").await?;
        self.record("opens", Some(opened["shown"] == true && dismissed), json!({ "opened": opened, "dismissed": dismissed }), note);
        Ok(Some(layout))
    }

    async fn files_reader(&mut self, entry: &Entry, opened: &Value, bounds: &Value) -> Result<bool> {
        let file = entry.parts.get("file").cloned().ok_or("No file row mapped")?;
        let reader = entry.parts.get("reader").cloned().ok_or("No reader mapped")?;
        if self.wait_locator(&file, 800).await?.is_none() {
            self.record("opens", None, opened.clone(), "The Files tab opened. This scratch session has no file row.");
            return Ok(false);
        }
        self.click(&file, "left").await?;
        let found = self.wait_locator(&reader, 1800).await?;
        self.pause(340).await;
        self.capture("file-reader").await?;
        let window = self.viewport();
        let reader_bounds = geometry(found, None, window);
        self.record("opens", Some(opened["shown"] == true && found.is_some()), json!({ "opened": opened, "fileOpened": found.is_some() }), "");
        self.record("in_window", Some(bounds["inWindow"] == true && reader_bounds["inWindow"] == true),
            json!({ "files": bounds, "reader": reader_bounds }), "");
        Ok(found.is_some())
    }

    async fn conversation_scroll(&mut self, entry: &Entry) -> Result {
        let trigger = entry.trigger.clone();
        let mut states: Vec<(&str, Layout)> = vec![("closed", self.layout(&trigger).await?)];
        if let Some(rect) = match &trigger { Some(t) => self.locate(t).await?, None => None } {
            let (x, y) = rect.center();
            self.move_to(x, y).await?;
            self.pause(340).await;
        }
        states.push(("hover", self.layout(&trigger).await?));
        let surface = self.surface_of(entry).await?.ok_or("The transcript is not on the accessibility bus")?;
        let position = |app: &mut Desktop| {
            json!({ "top": f32::from(app.list.scroll_px_offset_for_scrollbar().y),
                "max": f32::from(app.list.max_offset_for_scrollbar().y), "item": app.list.logical_scroll_top().item_ix })
        };
        let before = self.access(|app, _, _| position(app))?;
        let mut bounds = vec![self.geometry(entry).await?];
        let (_, vh) = self.viewport();
        let (x, y) = (surface.x + surface.width / 2., (surface.y + surface.height / 2.).min(vh / 2.));
        self.wheel(x, y, -12).await?;
        self.pause(550).await;
        let up = self.access(|app, _, _| position(app))?;
        self.capture("wheel-up").await?;
        self.wheel(x, y, 4).await?;
        self.pause(400).await;
        let down = self.access(|app, _, _| position(app))?;
        self.capture("wheel-down").await?;
        let mut jumped_with_button = false;
        if let Some(jump) = entry.parts.get("jump").cloned()
            && self.wait_locator(&jump, 500).await?.is_some()
        {
            self.click(&jump, "left").await?;
            self.pause(450).await;
            self.capture("jump-to-bottom").await?;
            jumped_with_button = true;
        }
        let jumped = self.access(|app, _, _| position(app))?;
        bounds.push(self.geometry(entry).await?);
        states.push(("open", self.layout(&trigger).await?));
        let original = self.session.clone();
        let other = self.sessions.iter().find(|s| Some(*s) != original.as_ref()).cloned();
        let mut switched = false;
        let mut restored = false;
        if let (Some(other), Some(original)) = (other, original) {
            switched = self.switch_to(&other).await?;
            if switched {
                self.pause(340).await;
                bounds.push(self.geometry(entry).await?);
                self.capture("other-session").await?;
                restored = self.switch_to(&original).await?;
                self.pause(450).await;
                self.capture("original-session").await?;
                bounds.push(self.geometry(entry).await?);
            }
        }
        let after = self.access(|app, _, _| position(app))?;
        states.push(("closedAgain", self.layout(&trigger).await?));
        let (stable, shift) = layout_result(&states);
        let mut notes = Vec::new();
        if before["top"] == up["top"] || up["top"] == down["top"] {
            notes.push("Could not verify wheel movement in both directions.");
        }
        if !jumped_with_button {
            notes.push("The jump button did not appear at this scroll depth.");
        }
        if !switched || !restored {
            notes.push("Could not verify the round trip between two allowlisted open sessions.");
        }
        let note = notes.join(" ");
        let in_window = bounds.iter().all(|b| b["inWindow"] == true);
        self.record("in_window", Some(in_window), json!({ "bounds": bounds, "before": before, "up": up, "down": down,
            "jumped": jumped, "jumpedWithButton": jumped_with_button, "after": after, "switched": switched, "restored": restored }), note.clone());
        self.record("no_layout_shift", Some(stable), shift, note);
        Ok(())
    }

    /// Switches sessions the way a person would: the tab if it is in the dock, else the palette.
    async fn switch_to(&mut self, id: &str) -> Result<bool> {
        if self.scratch_only() && !self.sessions.iter().any(|scratch| scratch == id) {
            return Ok(false);
        }
        let name = self.access({
            let id = id.to_owned();
            move |app, _, _| app.store.roster.iter().find(|s| s.id == id).map(|s| s.name.clone())
        })?;
        let Some(name) = name else { return Ok(false) };
        let tab = Locator { role: Some("page tab".into()), name: Some(name.clone()), within: Some("Open sessions".into()), ..Default::default() };
        if self.locate(&tab).await?.is_some() {
            self.click(&tab, "left").await?;
        } else {
            let composer = Locator { role: Some("entry".into()), name: Some("Message".into()), ..Default::default() };
            self.click(&composer, "left").await?;
            self.key("ctrl+k").await?;
            self.pause(500).await;
            let typed: String = name.chars().filter(|c| c.is_ascii() && !c.is_ascii_control()).collect();
            self.call(json!({ "op": "type", "text": typed })).await?;
            self.pause(500).await;
            let row = Locator { prefix: Some(name.clone()), within: Some("Sessions".into()), ..Default::default() };
            if self.locate(&row).await?.is_some() {
                self.click(&row, "left").await?;
            }
            if self.tags()?.contains(&"dialog") {
                self.key("Escape").await?;
            }
        }
        for _ in 0..50 {
            if self.access({
                let id = id.to_owned();
                move |app, _, _| app.is_selected(&id)
            })? {
                return Ok(true);
            }
            self.pause(50).await;
        }
        Ok(false)
    }

    /// Scrolls the transcript to a mapped row the way Find does, loading older pages if needed.
    async fn reveal_row(&mut self, row: Option<String>) -> Result {
        let Some(row) = row else {
            return Ok(());
        };
        let deadline = Instant::now() + Duration::from_secs(25);
        loop {
            let target = row.clone();
            let found = self.access(move |app, window, cx| {
                app.jump_to_conversation_item(&target, window, cx) && !app.store.active.history_loading
            })?;
            if found {
                break;
            }
            if Instant::now() > deadline {
                return Err(format!("{UNAVAILABLE}Row {row} was not found in the session history."));
            }
            self.pause(400).await;
        }
        // Let the find flash fade before the closed state is captured.
        self.pause(1400).await;
        Ok(())
    }

    /// Local stand-ins for server frames, like the web runner's pushed fixtures; nothing is sent.
    async fn fixture(&mut self, name: &str) -> Result {
        match name {
            "panels-diff-open" | "panels-diff-file" | "panels-diff-detail" => {
                let open = name == "panels-diff-open";
                let detail = name == "panels-diff-detail";
                self.access(move |app, window, cx| -> Result {
                    if !guard().is_some_and(|guard| !guard.scratch_writes) {
                        return Err("Diff fixture requires blocked writes".into());
                    }
                    let session = app.store.selected()
                        .filter(|row| row.cwd.ends_with("/gpui-scratch"))
                        .ok_or("Diff fixture requires a selected scratch session")?.id.clone();
                    let id = "behave-panel-diff";
                    let path = "pagination-b.txt";
                    let frame = if !detail {
                        json!({ "type": "events", "sessionId": session, "events": [{
                            "type": "changes", "seq": app.store.active.last_seq + 1,
                            "sessionId": session, "id": id, "turn": id, "owner": id, "main": true,
                            "name": "Panel fixture changes", "add": 2, "rm": 2, "more": 0,
                            "files": [{ "path": path, "add": 2, "rm": 2, "created": false }]
                        }] })
                    } else {
                        json!({ "type": "changes-detail", "sessionId": session, "id": id, "path": path,
                            "diff": { "path": path, "add": 2, "rm": 2, "created": false, "note": null,
                                "truncated": false, "revertable": true,
                                "hunks": [
                                    { "a": 1, "b": 1, "lines": [["-", "Before"], ["+", "First change"]] },
                                    { "a": 3, "b": 3, "lines": [["-", "Before"], ["+", "Second change"]] }
                                ]
                            }
                        })
                    };
                    let message = serde_json::from_value(frame).map_err(|error| error.to_string())?;
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    if open && !app.open_changes_diff(id, Some(path), window, cx) {
                        return Err("Cannot open fixture diff".into());
                    }
                    Ok(())
                })?
            }
            "panels-agent" => self.access(|app, _, cx| -> Result {
                if !guard().is_some_and(|guard| !guard.scratch_writes) {
                    return Err("Panel fixture requires blocked writes".into());
                }
                let session = app.store.selected()
                    .filter(|row| row.cwd.ends_with("/gpui-scratch"))
                    .ok_or("Panel fixture requires a selected scratch session")?.id.clone();
                let agent = serde_json::from_value(json!({
                    "id": "behave-panel-agent", "taskId": "behave-panel-task", "main": false,
                    "name": "Panel fixture agent", "model": "claude", "effort": null,
                    "state": "running", "startedAt": 0, "endedAt": null, "tokens": null,
                    "window": null, "steps": {
                        "total": 2, "done": 1, "avgMs": null, "lastAt": 0, "task": "Panel fixture tasks"
                    },
                    "stepLog": ["Panel fixture completed step", "Panel fixture current step"],
                    "now": "Panel fixture current step", "files": [], "said": "", "rev": 1,
                    "followUpCount": 0, "lastFollowUp": null, "canStop": true,
                    "kind": "claude", "canMessage": true
                })).map_err(|error| error.to_string())?;
                app.store.panels.insert(session, crate::protocol::Panel {
                    active: true, agents: vec![agent], procs: Vec::new(),
                });
                cx.notify();
                Ok(())
            })?,
            "dock-tabs" | "dock-many" | "dock-group" | "dock-commander" => {
                let count = if name == "dock-many" { 14 } else { 3 };
                self.access(|app, _, cx| -> Result {
                    use crate::protocol::{GroupMember, GroupState, SessionSummaryGroup};
                    let mut source = app.store.selected().filter(|row| row.cwd.ends_with("/gpui-scratch"))
                        .ok_or("Dock fixtures require a selected scratch session")?.clone();
                    source.group = None;
                    let mut roster = vec![source.clone()];
                    for index in 1..=count {
                        let mut row = source.clone();
                        row.id = format!("behave-dock-{index}");
                        row.name = format!("Dock fixture {index:02}");
                        row.needs_you = false;
                        row.background = false;
                        row.state = crate::protocol::DockState::Idle;
                        roster.push(row);
                    }
                    if name == "dock-commander" {
                        roster[1].kind = Some(crate::protocol::SessionKind::Commander);
                        if let Some(settings) = &mut app.store.settings {
                            settings.commander = Some(true);
                        }
                    }
                    if name == "dock-group" {
                        for row in &mut roster[1..3] {
                            row.cwd = format!("{}/dock-group-fixture", source.cwd);
                            row.worktree_repo = None;
                            row.group = Some(SessionSummaryGroup {
                                id: "behave-dock-group".into(), main_id: "behave-dock-1".into(),
                            });
                        }
                        let member = |row: &crate::protocol::SessionSummary| GroupMember {
                            id: row.id.clone(), saved_id: None, name: row.name.clone(),
                            cwd: row.cwd.clone(), provider: row.provider.clone(), worktree: None,
                        };
                        app.store.groups.push(GroupState {
                            id: "behave-dock-group".into(), main: member(&roster[1]),
                            children: vec![member(&roster[2])], revision: 0., read: 0.,
                            touched_at: 0., unread: 0., cleanup_at: None, cleanup_notice: false,
                        });
                    }
                    app.store.replace_roster(roster);
                    for id in &app.store.tab_order {
                        app.dock_tab_focus.entry(id.clone()).or_insert_with(|| cx.focus_handle());
                    }
                    cx.notify();
                    Ok(())
                })?
            }
            "dock-close-ack" => {
                let closed = guard().and_then(|g| g.dropped.iter().find(|row| {
                    row["scenario"] == self.id && row["type"] == "close" && row["scratch"] == true
                }).and_then(|row| row["sessionId"].as_str()).map(str::to_owned))
                    .filter(|id| id.starts_with("behave-dock-")).ok_or("No close request for a dock fixture")?;
                self.access(|app, window, cx| {
                    let open = app.store.roster.iter().filter(|row| row.id != closed).cloned().collect();
                    let message = crate::protocol::ServerMessage::Sessions { open, commander: None };
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                })
            }
            "dock-summary-reply" | "dock-commander-reply" => {
                let frame = if name == "dock-summary-reply" {
                    json!({ "type": "group-summary", "sessionId": "behave-dock-1", "text": "[behave-dock-1] Dock fixture decision" })
                } else {
                    json!({ "type": "commander-log", "entries": [
                        { "id": "dock-log", "at": 0, "by": "commander", "text": "Dock fixture log entry", "open": false }
                    ] })
                };
                let message = serde_json::from_value(frame).map_err(|error| error.to_string())?;
                self.access(|app, window, cx| {
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                })
            }
            "toast" => self.access(|app, _, cx| {
                app.capture_debug_toast();
                cx.notify();
            }),
            "reconnect" => self.access(|app, _, cx| {
                app.outbound.close();
                cx.notify();
            }),
            "links" | "stopped" | "queued" | "icons" => {
                if name == "icons" {
                    // A local parent link, so the "Branched from" row shows; nothing is sent.
                    self.access(|app, _, cx| {
                        let current = app.store.current.clone();
                        if let Some(entry) = app.store.roster.iter_mut().find(|s| Some(&s.id) == current.as_ref()) {
                            entry.parent = Some(crate::protocol::BranchLink { id: "behave-parent".into(), name: "Behavior parent".into() });
                        }
                        cx.notify();
                    })?;
                }
                let events = match name {
                    "icons" => json!([{ "type": "user", "id": "behave-phone", "text": "Behavior fixture: from the phone", "phone": true }]),
                    "links" => json!([
                        { "type": "user", "id": "behave-links-prompt", "text": "Behavior fixture: links" },
                        { "type": "text", "id": "behave-links-reply", "delta": format!(
                            "[The pagination note]({}/pagination-a.txt) and [an example site](https://example.com/) are the links fixture.",
                            std::env::var("TARCSWEB_BEHAVE_SCRATCH_DIR").unwrap_or_default()) },
                    ]),
                    "stopped" => json!([{ "type": "user", "id": "behave-stopped", "text": "Behavior fixture: stopped prompt", "stopped": true }]),
                    _ => json!([{ "type": "user", "id": "behave-queued", "text": "Behavior fixture: queued prompt", "queued": true }]),
                };
                self.access(move |app, window, cx| -> Result {
                    let session = app.store.current.clone().ok_or("No selected session")?;
                    let mut events = events;
                    for (i, event) in events.as_array_mut().into_iter().flatten().enumerate() {
                        event["seq"] = json!(app.store.active.last_seq + 1 + i as i64);
                        event["sessionId"] = json!(session);
                    }
                    let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                        "type": "events", "sessionId": session, "events": events,
                    }))
                    .map_err(|e| format!("fixture frame: {e}"))?;
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                    Ok(())
                })?
            }
            "permission" | "question" | "round" => {
                let event = if name == "permission" {
                    json!({ "type": "permission", "id": "behave-permission", "tool": "Bash",
                        "summary": "List the scratch folder", "command": "ls" })
                } else if name == "round" {
                    json!({ "type": "tool", "id": "behave-round", "name": "mcp__app__ask_round", "verb": "Ask",
                        "summary": "Behavior fixture round", "detail": { "kind": "round", "round": {
                            "title": "Behavior fixture round", "questions": [{
                                "title": "Which density should the fixture use?", "setup": "", "why": "",
                                "recommended": null, "options": [
                                    { "label": "Dense", "description": "Tight rows for long lists" },
                                    { "label": "Roomy", "description": "More air between the rows" }] }] } } })
                } else {
                    json!({ "type": "permission", "id": "behave-question", "tool": "AskUserQuestion",
                        "summary": "Behavior fixture question", "questions": [{
                            "question": "Which layout should the fixture use?", "header": "Layout",
                            "multiSelect": false, "options": [
                                { "label": "Compact", "description": "Dense rows" },
                                { "label": "Comfortable", "description": "More spacing" },
                                { "label": "Spacious", "description": "Large cards" }] }] })
                };
                self.access(move |app, window, cx| -> Result {
                    let session = app.store.current.clone().ok_or("No selected session")?;
                    let mut event = event;
                    event["seq"] = json!(app.store.active.last_seq + 1);
                    event["sessionId"] = json!(session);
                    let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                        "type": "events", "sessionId": session, "events": [event],
                    }))
                    .map_err(|e| format!("fixture frame: {e}"))?;
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                    Ok(())
                })?
            }
            // An interactive render_ui card with its saved picture, for the live-frame scenarios.
            "render-ui" => self.access(|app, window, cx| -> Result {
                let session = app.store.current.clone().ok_or("No selected session")?;
                let html = "<style>button{font:inherit;padding:10px 18px;border-radius:8px;border:1px solid var(--line);background:var(--tint);color:var(--ink);cursor:pointer}button:hover{background:var(--accent);color:var(--bg)}input{font:inherit;margin-top:14px;padding:8px;width:340px}</style><h3 style=\"margin:0 0 12px\">Live counter</h3><button onclick=\"this.textContent='Clicked '+(++n)+' times'\">Clicked 0 times</button><br><input placeholder=\"Type here\"><p style=\"color:var(--muted);font-size:15px\">Small 15px text to check sharpness at the window scale.</p><script>let n=0</script>";
                let png = std::env::var("BEHAVE_LIVE_PNG").ok();
                let seq = app.store.active.last_seq;
                let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                    "type": "events", "sessionId": session, "events": [
                        { "type": "tool", "seq": seq + 1, "sessionId": session, "id": "behave-render-ui",
                          "name": "mcp__visual__render_ui", "verb": "Render", "summary": "Live counter fixture",
                          "detail": { "kind": "visual", "html": html, "width": 640, "height": 304,
                              "durationMs": 0, "title": "Live counter fixture", "interactive": true } },
                        { "type": "tool-result", "seq": seq + 2, "sessionId": session, "id": "behave-render-ui",
                          "error": null, "png": png, "theme": "auto" }
                    ],
                }))
                .map_err(|e| format!("fixture frame: {e}"))?;
                app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                cx.notify();
                Ok(())
            })?,
            // A render_ui page naming a server-signed local image in an <img> and in CSS url(); BEHAVE_MEDIA_URL is that URL.
            "render-ui-media" => self.access(|app, window, cx| -> Result {
                let session = app.store.current.clone().ok_or("No selected session")?;
                let media = std::env::var("BEHAVE_MEDIA_URL").map_err(|_| "BEHAVE_MEDIA_URL is not set")?;
                let html = format!("<img src=\"{media}\" style=\"display:block;width:300px\"><div style=\"margin-top:10px;width:300px;height:90px;border:2px solid var(--accent);background:url('{media}') center/cover\"></div>");
                let seq = app.store.active.last_seq;
                let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                    "type": "events", "sessionId": session, "events": [
                        { "type": "tool", "seq": seq + 1, "sessionId": session, "id": "behave-render-media",
                          "name": "mcp__visual__render_ui", "verb": "Render", "summary": "Media fixture",
                          "detail": { "kind": "visual", "html": html, "width": 640, "height": 304,
                              "durationMs": 0, "title": "Media fixture", "interactive": false } },
                        { "type": "tool-result", "seq": seq + 2, "sessionId": session, "id": "behave-render-media",
                          "error": null, "theme": "auto" }
                    ],
                }))
                .map_err(|e| format!("fixture frame: {e}"))?;
                app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                cx.notify();
                Ok(())
            })?,
            // An interactive render_ui page that shows whether it got the mouse release of a press.
            "render-ui-drag" => self.access(|app, window, cx| -> Result {
                let session = app.store.current.clone().ok_or("No selected session")?;
                let html = "<div id=\"s\" style=\"font-size:40px;padding:20px;border:2px dashed var(--line)\">ready</div><script>addEventListener('mousedown',()=>s.textContent='pressed');addEventListener('mouseup',()=>s.textContent='released')</script>";
                let seq = app.store.active.last_seq;
                let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                    "type": "events", "sessionId": session, "events": [
                        { "type": "tool", "seq": seq + 1, "sessionId": session, "id": "behave-render-drag",
                          "name": "mcp__visual__render_ui", "verb": "Render", "summary": "Drag fixture",
                          "detail": { "kind": "visual", "html": html, "width": 640, "height": 228,
                              "durationMs": 0, "title": "Drag fixture", "interactive": true } },
                        { "type": "tool-result", "seq": seq + 2, "sessionId": session, "id": "behave-render-drag",
                          "error": null, "theme": "auto" }
                    ],
                }))
                .map_err(|e| format!("fixture frame: {e}"))?;
                app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                cx.notify();
                Ok(())
            })?,
            // render_ui pages larger than their declared canvas: a 390x844 phone and a 1200x700 board.
            "render-ui-phone" | "render-ui-phone-anim" | "render-ui-wide" => {
                let phone = name != "render-ui-wide";
                // The animated phone keeps the screencast busy, so its frames never settle.
                let spin = if name == "render-ui-phone-anim" { "<style>@keyframes spin{to{transform:rotate(360deg)}}</style><i style=\"display:inline-block;width:18px;height:18px;margin-left:10px;border:3px solid #fff;border-top-color:transparent;border-radius:50%;animation:spin 1s linear infinite\"></i>" } else { "" };
                self.access(move |app, window, cx| -> Result {
                    let session = app.store.current.clone().ok_or("No selected session")?;
                    let (id, title, html, width, height) = if phone {
                        ("behave-render-phone", "Phone fixture",
                         format!("<div style=\"width:390px;height:844px;border-radius:44px;background:#2f6b4f;color:#fff;padding:28px;box-sizing:border-box;display:flex;flex-direction:column;justify-content:space-between;font-size:22px\"><b>Top of phone 20:41{spin}</b><span>Middle row</span><b style=\"background:#d4898a;padding:8px\">Bottom edge marker</b></div>"),
                         430, 608)
                    } else {
                        ("behave-render-wide", "Wide fixture",
                         format!("<div style=\"width:1200px;height:700px;background:linear-gradient(90deg,#3b7a57,#9cc0d6);display:flex;justify-content:space-between;align-items:flex-end;padding:20px;box-sizing:border-box;color:#fff;font-size:28px\"><span>Left edge</span><span>Right bottom edge</span></div>"),
                         1200, 700)
                    };
                    let seq = app.store.active.last_seq;
                    let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                        "type": "events", "sessionId": session, "events": [
                            { "type": "tool", "seq": seq + 1, "sessionId": session, "id": id,
                              "name": "mcp__visual__render_ui", "verb": "Render", "summary": title,
                              "detail": { "kind": "visual", "html": html, "width": width, "height": height,
                                  "durationMs": 0, "title": title, "interactive": false } },
                            { "type": "tool-result", "seq": seq + 2, "sessionId": session, "id": id,
                              "error": null, "theme": "auto" }
                        ],
                    }))
                    .map_err(|e| format!("fixture frame: {e}"))?;
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                    Ok(())
                })?
            }
            // A pending ask_prototype with two variants, each with named controls, for the live prototype scenario.
            "prototype" => self.access(|app, window, cx| -> Result {
                let session = app.store.current.clone().ok_or("No selected session")?;
                let page = |accent: &str| format!("<style>label{{display:block;margin:0 0 10px}}input[type=text]{{font:inherit;padding:8px;width:320px}}h3{{margin:0 0 12px;color:{accent}}}</style><h3>Headline</h3><label><input type=\"text\" name=\"headline\" placeholder=\"Type a headline\"></label><label>Speed <input type=\"range\" name=\"speed\" min=\"0\" max=\"10\" value=\"4\"></label><p style=\"font-size:15px;color:var(--muted)\">Pick a variant, set the fields and send.</p>");
                let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                    "type": "events", "sessionId": session, "events": [
                        { "type": "tool", "seq": app.store.active.last_seq + 1, "sessionId": session, "id": "behave-prototype",
                          "name": "mcp__app__ask_prototype", "verb": "Ask", "summary": "Proto fixture",
                          "detail": { "kind": "prototype", "html": "", "width": 640, "height": 304,
                              "title": "Proto fixture", "question": "Which headline style reads better?",
                              "variants": [{ "label": "Calm", "html": page("var(--ink)") }, { "label": "Bold", "html": page("var(--accent)") }],
                              "placeholders": "The copy is a stand-in." } }
                    ],
                }))
                .map_err(|e| format!("fixture frame: {e}"))?;
                app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                cx.notify();
                Ok(())
            })?,
            name if name.starts_with("uimap-") => self.parity_fixture(name),
            other => Err(format!("Unknown fixture {other}")),
        }
    }

    fn parity_fixture(&mut self, name: &str) -> Result {
        if !guard().is_some_and(|guard| !guard.scratch_writes) {
            return Err("Parity fixtures require blocked server writes".into());
        }
        if name == "uimap-offline" {
            self.connection_before_fixture = Some(self.access(|app, _, _| app.store.connection)?);
        }
        let connection = if name == "uimap-online" {
            self.connection_before_fixture.take()
        } else {
            None
        };
        let attempt = self.attempt;
        self.access(|app, window, cx| -> Result {
            use crate::protocol::{BranchLink, DockState, RemoteState, RemoteStateState, Status};
            let session = app.store.selected().filter(|row| row.cwd.ends_with("/gpui-scratch"))
                .ok_or_else(|| format!("{UNAVAILABLE}A selected scratch session is required for {name}"))?;
            let id = session.id.clone();
            let cwd = session.cwd.clone();
            match name {
                "uimap-rail" | "uimap-sidebar" | "uimap-top" => {
                    app.panel_ui.preferences.dock_layout = match name {
                        "uimap-rail" => crate::dock::DockLayout::Rail,
                        "uimap-sidebar" => crate::dock::DockLayout::Sidebar,
                        _ => crate::dock::DockLayout::Top,
                    };
                }
                "uimap-offline" => app.store.connection = crate::state::ConnectionState::Disconnected,
                "uimap-online" => app.store.connection = connection.ok_or("No fixture connection to restore")?,
                "uimap-stale" => app.stale = true,
                "uimap-empty-conversation" => app.store.active = Default::default(),
                "uimap-notice" | "uimap-error" => {
                    let message = Self::fixture_message(json!({
                        "type": "notice", "message": "Parity fixture notice",
                        "tone": if name == "uimap-notice" { "info" } else { "error" },
                    }))?;
                    app.receive(message, window, cx);
                }
                "uimap-info-clear" => app.store.notifications.entry(id).or_default().heads_ups.clear(),
                "uimap-info-notice" => {
                    let notice = serde_json::from_value(json!({
                        "id": format!("behave-info-{attempt}"), "need": false,
                        "text": "Parity fixture information", "detail": "", "action": null,
                        "dismissable": true,
                    })).map_err(|error| error.to_string())?;
                    app.store.notifications.entry(id).or_default().heads_ups.push(notice);
                }
                "uimap-working" | "uimap-clock" | "uimap-compacting" | "uimap-idle" => {
                    let active = matches!(name, "uimap-working" | "uimap-clock");
                    app.store.active.transcript.status = if active { Status::Working } else { Status::Idle };
                    let notices = app.store.notifications.entry(id.clone()).or_default();
                    notices.working_step = "Reviewing the fixture".into();
                    notices.compacting = name == "uimap-compacting";
                    if name == "uimap-clock" {
                        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                            .map_err(|error| error.to_string())?.as_secs_f64() * 1000.;
                        let agent = serde_json::from_value(json!({
                            "id": "behave-clock", "taskId": "behave-clock", "main": true,
                            "name": "Parity fixture agent", "model": "claude", "effort": null,
                            "state": "running", "startedAt": now - 5000., "endedAt": null,
                            "tokens": null, "window": null, "steps": null, "stepLog": [],
                            "now": "Reviewing the fixture", "files": [], "said": "",
                            "rev": 1, "followUpCount": 0, "lastFollowUp": null, "canStop": false,
                            "kind": "claude", "canMessage": false
                        })).map_err(|error| error.to_string())?;
                        app.store.panels.insert(id, crate::protocol::Panel {
                            active: true, agents: vec![agent], procs: Vec::new(),
                        });
                    }
                }
                "uimap-usage" | "uimap-usage-empty" => {
                    app.panel_ui.usage = if name == "uimap-usage" {
                        let usage = serde_json::from_value(json!({
                            "ctx": { "pct": 42, "used": 42000, "max": 100000, "compactAt": null, "handoffAt": null },
                            "cost": null, "tokens": null, "compacting": false
                        })).map_err(|error| error.to_string())?;
                        Some((id, usage))
                    } else {
                        None
                    };
                }
                "uimap-suggestion" => {
                    app.prompt_suggestion = Some("Review the parity fixture".into());
                }
                "uimap-other-waiting" | "uimap-other-working" | "uimap-other-background" => {
                    let mut row = session.clone();
                    row.id = "behave-dock-elsewhere".into();
                    row.name = "Parity fixture in a second folder".into();
                    row.cwd = format!("{cwd}/parity-fixture");
                    row.group = None;
                    row.needs_you = name == "uimap-other-waiting";
                    row.background = name == "uimap-other-background";
                    row.state = match name {
                        "uimap-other-waiting" => DockState::Waiting,
                        "uimap-other-working" => DockState::Working,
                        _ => DockState::Idle,
                    };
                    let mut roster = app.store.roster.clone();
                    roster.retain(|item| item.id != row.id);
                    roster.push(row);
                    app.store.replace_roster(roster);
                }
                "uimap-terminal-absent" | "uimap-terminal-waiting" | "uimap-terminal-working" | "uimap-terminal-idle" => {
                    app.store.terminal.clear();
                    if name != "uimap-terminal-absent" {
                        app.store.terminal.push(crate::protocol::TerminalSession {
                            id: "behave-terminal-fixture".into(),
                            cwd,
                            name: Some("Parity fixture terminal".into()),
                            state: match name {
                                "uimap-terminal-waiting" => DockState::Waiting,
                                "uimap-terminal-working" => DockState::Working,
                                _ => DockState::Idle,
                            },
                            last_active: 0,
                            asks: Vec::new(),
                        });
                    }
                }
                "uimap-settings-pending" | "uimap-settings-saved" | "uimap-settings-error" => {
                    app.panel_ui.settings_request = (name == "uimap-settings-pending").then(|| "behave-settings".into());
                    app.panel_ui.settings_result = match name {
                        "uimap-settings-saved" => Some("Saved".into()),
                        "uimap-settings-error" => Some("The server rejected the fixture setting.".into()),
                        _ => None,
                    };
                }
                "uimap-mcp-empty" | "uimap-mcp-ready" | "uimap-mcp-busy" | "uimap-mcp-auth" | "uimap-mcp-failed" => {
                    let servers = if name == "uimap-mcp-empty" {
                        json!([])
                    } else {
                        let state = match name {
                            "uimap-mcp-auth" => "needs-auth",
                            "uimap-mcp-failed" => "failed",
                            _ => "connected",
                        };
                        json!([{ "key": "parity-fixture", "group": "project", "on": false, "state": state }])
                    };
                    let message = Self::fixture_message(json!({
                        "type": "mcp", "sessionId": id, "servers": servers, "live": true,
                        "phase": (name == "uimap-mcp-busy").then_some("restarting")
                    }))?;
                    app.receive(message, window, cx);
                }
                "uimap-handoff-writing" | "uimap-handoff-compacting" | "uimap-handoff-handing"
                | "uimap-handoff-done" | "uimap-handoff-failed" => {
                    let phase = name.trim_start_matches("uimap-handoff-");
                    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)
                        .map_err(|error| error.to_string())?.as_secs_f64() * 1000.;
                    let start = now - 65_000.;
                    let steps = match phase {
                        "writing" => json!({ "writing": start }),
                        "compacting" | "failed" => json!({ "writing": start, "compacting": start + 41_000. }),
                        _ => json!({ "writing": start, "compacting": start + 41_000., "handing": start + 58_000. }),
                    };
                    let ended = matches!(phase, "done" | "failed").then_some(now - 1000.);
                    let handoff = serde_json::from_value(json!({
                        "phase": phase, "steps": steps, "startedAt": start, "endedAt": ended,
                        "pre": 503010, "post": (phase == "done").then_some(41200),
                        "path": (phase == "failed").then_some("notes/handoff.md"),
                        "error": (phase == "failed").then_some("Compaction did not finish"),
                        "held": if phase == "handing" { json!(["Check the parity fixture"]) } else { json!([]) },
                    })).map_err(|error| error.to_string())?;
                    app.store.active.transcript.status = Status::Idle;
                    app.store.notifications.entry(id).or_default().handoff = Some(handoff);
                }
                "uimap-plan" | "uimap-plan-long" => {
                    let seq = app.store.active.last_seq + 1;
                    let third = if name == "uimap-plan-long" {
                        "Write a long verification step with enough words to wrap onto a second line in the docked session panel"
                    } else {
                        "Read the report"
                    };
                    let event = json!({
                        "type": "tool", "id": format!("behave-plan-{seq}"), "seq": seq, "sessionId": id,
                        "name": "Plan", "verb": "Plan", "summary": "Parity fixture plan",
                        "detail": { "kind": "plan", "plan": { "title": "Parity fixture plan", "steps": [
                            { "status": "done", "text": "Review completed" },
                            { "status": "doing", "text": "Review in progress" },
                            { "status": "todo", "text": third }
                        ] } }
                    });
                    let message = Self::fixture_message(json!({ "type": "events", "sessionId": id, "events": [event] }))?;
                    app.receive(message, window, cx);
                }
                "uimap-process" => {
                    let process = serde_json::from_value(json!({
                        "id": "behave-process", "command": "printf fixture", "label": "Parity fixture process",
                        "state": "running", "startedAt": 0, "endedAt": null, "summary": null,
                        "exit": null
                    })).map_err(|error| error.to_string())?;
                    app.store.panels.entry(id).or_insert_with(|| crate::protocol::Panel {
                        active: true, agents: Vec::new(), procs: Vec::new(),
                    }).procs = vec![process];
                }
                "uimap-process-log" | "uimap-process-log-raw" | "uimap-process-log-empty" => {
                    let raw = name == "uimap-process-log-raw";
                    let text = match name {
                        "uimap-process-log-empty" => String::new(),
                        "uimap-process-log-raw" => "stdout: fixture started\nstderr: example warning".into(),
                        _ => (1..=35).map(|n| format!("Fixture output line {n}\n")).collect(),
                    };
                    let message = Self::fixture_message(json!({
                        "type": "proc-log", "sessionId": id, "taskId": "behave-process",
                        "ended": false, "quiet": null, "shown": if raw { "file" } else { "live" },
                        "source": if raw { "file" } else { "live" }, "text": text,
                        "sources": [
                            { "key": "live", "kind": "live", "label": "Live output", "bytes": 128 },
                            { "key": "file", "kind": "file", "label": "Raw output", "bytes": 128 }
                        ]
                    }))?;
                    app.receive(message, window, cx);
                }
                "uimap-project" | "uimap-project-starting" | "uimap-project-running" | "uimap-project-failed"
                | "uimap-project-blocked" | "uimap-project-suggestion" | "uimap-project-prod-building"
                | "uimap-project-prod-starting" | "uimap-project-prod-running" | "uimap-project-prod-failed"
                | "uimap-project-action-running" | "uimap-project-action-done" | "uimap-project-action-failed" => {
                    let state = name.strip_prefix("uimap-project-").unwrap_or("stopped");
                    let (command, phase, step, ports) = match state {
                        "prod-building" => ("behave-production", "starting", Some([1, 2]), vec![]),
                        "prod-starting" => ("behave-production", "starting", Some([2, 2]), vec![]),
                        "prod-running" => ("behave-production", "running", None, vec![12346]),
                        "prod-failed" => ("behave-production", "failed", Some([1, 2]), vec![]),
                        "action-running" => ("behave-action", "running", None, vec![]),
                        "action-done" => ("behave-action", "done", None, vec![]),
                        "action-failed" => ("behave-action", "failed", None, vec![]),
                        _ => ("behave-service", state, None, vec![12345]),
                    };
                    let runs = if matches!(phase, "stopped" | "suggestion") {
                        json!([])
                    } else {
                        let mut run = json!({
                            "id": command, "phase": phase, "startedAt": 0, "ports": ports, "step": step,
                            "mb": null, "errors": "Example command error"
                        });
                        if phase == "blocked" {
                            run["holder"] = json!({ "pid": 123, "port": 12345, "name": "Fixture holder", "stoppable": false });
                        }
                        json!([run])
                    };
                    let suggestions = if phase == "suggestion" {
                        json!([{ "id": "behave-suggestion", "label": "Parity fixture suggestion",
                            "command": "printf suggested", "cwd": cwd, "kind": "action", "destructive": false,
                            "source": "finder", "why": "Example suggestion metadata" }])
                    } else {
                        json!([])
                    };
                    let message = Self::fixture_message(json!({ "type": "run-folder", "folder": {
                        "folder": cwd, "pm": null, "sources": ["fixture"],
                        "commands": [
                            { "id": "behave-service", "label": "Parity fixture service", "command": "printf service",
                              "cwd": cwd, "kind": "service", "destructive": false, "source": "package.json", "port": 12345, "web": true },
                            { "id": "behave-production", "label": "Parity fixture production", "command": "printf production",
                              "cwd": cwd, "kind": "prod", "destructive": false, "source": "package.json", "port": 12346, "build": "printf build" },
                            { "id": "behave-action", "label": "Parity fixture action", "command": "printf action",
                              "cwd": cwd, "kind": "action", "destructive": true, "source": "package.json" }
                        ], "runs": runs, "suggestions": suggestions, "elsewhere": 0, "finding": false
                    }}))?;
                    app.receive(message, window, cx);
                }
                "uimap-project-log" | "uimap-project-full-log" => {
                    let kind = if name == "uimap-project-log" { "run-log" } else { "run-full-log" };
                    let message = Self::fixture_message(json!({ "type": kind,
                        "folder": cwd, "id": "behave-service", "text": "First fixture line\nSecond fixture line"
                    }))?;
                    app.receive(message, window, cx);
                }
                "uimap-agent-done" | "uimap-agent-failed" | "uimap-agent-long" | "uimap-agent-long-count" => {
                    use crate::protocol::AgentState;
                    let agent = app.store.panels.get_mut(&id).and_then(|panel| panel.agents.first_mut())
                        .ok_or("Agent fixture is missing")?;
                    match name {
                        "uimap-agent-done" => agent.state = AgentState::Done,
                        "uimap-agent-failed" => agent.state = AgentState::Failed,
                        "uimap-agent-long-count" => if let Some(steps) = &mut agent.steps {
                            steps.done = 127.;
                            steps.total = 512.;
                        },
                        _ => if let Some(steps) = &mut agent.steps {
                            steps.task = "Parity fixture with a long readable title that wraps at the width of an individual task card".into();
                        },
                    }
                }
                _ => {
                    let row = app.store.roster.iter_mut().find(|row| row.id == id).ok_or("No fixture row")?;
                    match name {
                        "uimap-dock-long" => row.name = "Parity fixture long title with enough words to exceed the available width of the native tab and sidebar row".into(),
                        "uimap-dock-working" => row.state = DockState::Working,
                        "uimap-dock-waiting" => { row.state = DockState::Waiting; row.needs_you = true; }
                        "uimap-dock-done" => { row.state = DockState::Done; row.needs_you = false; }
                        "uimap-dock-idle" => { row.state = DockState::Idle; row.needs_you = false; }
                        "uimap-no-repo" => row.branch = None,
                        "uimap-repo" => row.branch = Some("parity-fixture-branch".into()),
                        "uimap-no-branch" => { row.parent = None; row.branches = None; }
                        "uimap-branch" | "uimap-branch-long" => {
                            row.branch = Some("parity-fixture-branch".into());
                            row.parent = Some(BranchLink { id: "behave-parent".into(),
                                name: if name == "uimap-branch" { "Parity fixture parent".into() }
                                    else { "Parity fixture parent with a long title that uses more room than the typical branch row".into() } });
                            row.branches = Some(vec![BranchLink { id: "behave-child".into(), name: "Parity fixture child".into() }]);
                        }
                        "uimap-worktree" => row.worktree = Some("parity-fixture-worktree".into()),
                        "uimap-cost" => row.cost = Some(Some(1.23)),
                        "uimap-preview" => row.last_reply = Some("Parity fixture reply preview".into()),
                        "uimap-mcp-capability" => row.caps.mcp_menu = true,
                        "uimap-remote-hidden" | "uimap-remote-off" => {
                            row.remote = None;
                            row.caps.remote = name == "uimap-remote-off";
                        }
                        "uimap-remote-connecting" | "uimap-remote-on" | "uimap-remote-error" => {
                            row.caps.remote = true;
                            let (state, url, error) = match name {
                                "uimap-remote-on" => (RemoteStateState::On, Some("https://example.invalid/remote-fixture".into()), None),
                                "uimap-remote-error" => (RemoteStateState::Error, None, Some("Fixture connection error".into())),
                                _ => (RemoteStateState::Connecting, None, None),
                            };
                            row.remote = Some(RemoteState { state, url, error });
                        }
                        _ => return Err(format!("Unknown parity fixture {name}")),
                    }
                }
            }
            cx.notify();
            Ok(())
        })?
    }

    fn fixture_message(frame: Value) -> Result<crate::server::Incoming> {
        let message = serde_json::from_value(frame).map_err(|error| format!("fixture frame: {error}"))?;
        Ok(crate::server::Incoming::Message(Box::new(message)))
    }

    fn scroll_position(&mut self) -> Result<Value> {
        self.access(|app, _, _| {
            let top = app.list.logical_scroll_top();
            let row = app.store.active.transcript.rows.get(top.item_ix).map(|r| r.id.to_string());
            json!({ "top": f32::from(app.list.scroll_px_offset_for_scrollbar().y),
                "max": f32::from(app.list.max_offset_for_scrollbar().y), "item": top.item_ix,
                "offsetInItem": f32::from(top.offset_in_item), "row": row,
                "older": app.store.active.older.is_some(), "loading": app.store.active.history_loading,
                "events": app.store.active.loaded_events, "following": app.list.is_following_tail() })
        })
    }

    /// Transcript scroll states: top, middle, older-history and jump-bottom.
    async fn conversation_state(&mut self, kind: &str, entry: &Entry) -> Result {
        let trigger = entry.trigger.clone();
        let surface = self.surface_of(entry).await?.ok_or("The transcript is not on the accessibility bus")?;
        self.capture("closed").await?;
        let mut states: Vec<(&str, Layout)> = vec![("closed", self.layout(&trigger).await?)];
        let (_, vh) = self.viewport();
        let (x, y) = (surface.x + surface.width / 2., (surface.y + surface.height / 2.).min(vh / 2.));
        self.move_to(x, y).await?;
        self.pause(340).await;
        states.push(("hover", self.layout(&trigger).await?));
        let before = self.scroll_position()?;
        let mut measured = json!({ "before": before });
        let mut bounds = vec![self.geometry(entry).await?];
        let mut note = String::new();
        match kind {
            "top" => {
                let mut stalled = 0;
                let mut last = before.clone();
                for _ in 0..40 {
                    self.wheel(x, y, -25).await?;
                    self.pause(300).await;
                    let now = self.scroll_position()?;
                    if now["loading"] == true {
                        stalled = 0;
                    } else if now["top"] == last["top"] && now["events"] == last["events"] {
                        stalled += 1;
                    }
                    last = now;
                    if stalled >= 3 {
                        break;
                    }
                }
                let reached = last["older"] == false && last["top"].as_f64().unwrap_or(1.).abs() < 1.;
                if !reached {
                    note = "Did not reach the first event within 40 wheel bursts.".into();
                }
                measured["top"] = last;
                measured["reachedTop"] = json!(reached);
                self.capture("top").await?;
            }
            "middle" => {
                self.wheel(x, y, -15).await?;
                self.pause(500).await;
                measured["middle"] = self.scroll_position()?;
                self.capture("middle").await?;
            }
            "older-history" => {
                let mut anchor = Value::Null;
                let mut after = Value::Null;
                for _ in 0..80 {
                    let now = self.scroll_position()?;
                    if now["loading"] == true || (!anchor.is_null() && now["events"] != anchor["events"]) {
                        break;
                    }
                    anchor = now;
                    self.wheel(x, y, -10).await?;
                    self.pause(150).await;
                }
                for _ in 0..60 {
                    let now = self.scroll_position()?;
                    if now["loading"] == false && now["events"] != anchor["events"] {
                        after = now;
                        break;
                    }
                    self.pause(100).await;
                }
                self.capture("older-loaded").await?;
                if after.is_null() {
                    return Err(format!("{UNAVAILABLE}No older page loaded while scrolling up."));
                }
                // The row under the viewport top must keep its place when the page is prepended.
                let kept = after["row"] == anchor["row"]
                    && (after["offsetInItem"].as_f64().unwrap_or(0.) - anchor["offsetInItem"].as_f64().unwrap_or(0.)).abs() <= 1.;
                measured["anchor"] = anchor;
                measured["after"] = after;
                measured["anchorKept"] = json!(kept);
                bounds.push(self.geometry(entry).await?);
                states.push(("loaded", self.layout(&trigger).await?));
                let (stable, mut shift) = layout_result(&states);
                shift["anchorKept"] = json!(kept);
                let in_window = bounds.iter().all(|b| b["inWindow"] == true);
                self.record("in_window", Some(in_window), json!({ "bounds": bounds, "scroll": measured }), "");
                self.record("no_layout_shift", Some(stable && kept), shift, if kept { "" } else { "The top row moved when older history was prepended." });
                return Ok(());
            }
            _ => {
                let jump = entry.parts.get("jump").cloned().ok_or("No jump button mapped")?;
                self.wheel(x, y, -20).await?;
                let started = Instant::now();
                let shown = self.wait_locator(&jump, 1500).await?;
                let ms = shown.map(|_| started.elapsed().as_millis() as u64);
                self.pause(200).await;
                self.capture("scrolled-up").await?;
                let window = self.viewport();
                let button = geometry(shown, None, window);
                self.record("opens", Some(ms.is_some_and(|ms| ms <= 500 + 300)), json!({ "ms": ms }),
                    "Measured from the end of the wheel burst, which takes about 300 ms to deliver.");
                states.push(("scrolled", self.layout(&trigger).await?));
                if shown.is_some() {
                    self.click(&jump, "left").await?;
                    self.pause(700).await;
                }
                let after = self.scroll_position()?;
                let bottom = after["following"] == true
                    || (after["top"].as_f64().unwrap_or(0.).abs() - after["max"].as_f64().unwrap_or(0.)).abs() <= 2.;
                measured["after"] = after;
                measured["reachedBottom"] = json!(bottom);
                measured["button"] = button.clone();
                self.capture("jumped").await?;
                if !bottom {
                    note = "The jump button did not reach the latest message.".into();
                }
                bounds.push(button);
            }
        }
        states.push(("closedAgain", self.layout(&trigger).await?));
        let (stable, shift) = layout_result(&states);
        let in_window = bounds.iter().all(|b| b["inWindow"] == true);
        self.record("in_window", Some(in_window), json!({ "bounds": bounds, "scroll": measured }), note.clone());
        self.record("no_layout_shift", Some(stable), shift, note);
        Ok(())
    }

    /// `area:attachment` puts the test image in the scratch draft; `area:sent-image` adds a local sent bubble with it.
    async fn area_setup(&mut self, setup: &str) -> Result {
        let image = PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shots/area-c-test.png"));
        if !image.is_file() {
            return Err(format!("{UNAVAILABLE}Missing test image {}", image.display()));
        }
        match setup {
            "area:attachment" => {
                self.access(move |app, window, cx| app.behave_reset_tray(vec![image], window, cx))?;
                let chip = Locator { role: Some("button".into()), name: Some("Draw on area-c-test.png".into()), ..Default::default() };
                self.wait_locator(&chip, 3000).await?.ok_or("The test image never reached the composer")?;
            }
            "area:sent-image" => {
                let src = image.to_string_lossy().into_owned();
                self.access(move |app, window, cx| -> Result {
                    let session = app.store.current.clone().ok_or("No selected session")?;
                    let event = json!({ "type": "user", "id": "behave-sent-image", "text": "Behavior fixture: sent image",
                        "files": [{ "name": "area-c-test.png", "kind": "image", "src": src }],
                        "seq": app.store.active.last_seq + 1, "sessionId": session });
                    let message: crate::protocol::ServerMessage = serde_json::from_value(json!({
                        "type": "events", "sessionId": session, "events": [event] }))
                    .map_err(|e| format!("fixture frame: {e}"))?;
                    app.receive(crate::server::Incoming::Message(Box::new(message)), window, cx);
                    cx.notify();
                    Ok(())
                })??;
                self.pause(600).await;
            }
            other => return Err(format!("Unknown setup {other}")),
        }
        self.pause(400).await;
        Ok(())
    }

    /// The image chip's remove button: visible, works by click and from the keyboard, and focus goes to the message.
    async fn attachment_remove(&mut self, entry: &Entry) -> Result {
        let remove = entry.trigger.clone().ok_or("No trigger mapped")?;
        let message = Locator { role: Some("entry".into()), name: Some("Message".into()), ..Default::default() };
        let tray = self.access(|app, _, _| app.behave_tray().len())?;
        let found = self.wait_locator(&remove, 1500).await?;
        let composer = self.locate(&Locator { name: Some("Composer".into()), ..Default::default() }).await?;
        self.capture("chip").await?;
        let inside = found.zip(composer).is_some_and(|(r, c)| {
            r.width >= 16. && r.height >= 16. && c.contains(r.x, r.y) && c.contains(r.right(), r.bottom())
        });
        self.record("remove_visible", Some(inside), json!({ "button": found, "composer": composer }), "");
        let Some(rect) = found else {
            return Err(format!("{UNAVAILABLE}The remove button was not found."));
        };
        let (x, y) = rect.center();
        self.move_to(x, y).await?;
        self.pause(300).await;
        self.capture("hover").await?;
        self.click_at(x, y, "left").await?;
        let gone = self.wait_locator_gone(&remove, 750).await?;
        let after = self.access(|app, _, _| app.behave_tray().len())?;
        let tree = self.tree(false).await?;
        let on_message = tree.focused().is_some_and(|f| tree.matches(f, &message));
        self.capture("removed").await?;
        self.record("remove_click", Some(gone && after + 1 == tray && on_message),
            json!({ "gone": gone, "before": tray, "after": after, "focusOnMessage": on_message }), "");
        self.area_setup("area:attachment").await?;
        // Shift+Tab in the message cycles the permission mode, so focus starts on the picture's button.
        let draw = Locator { role: Some("button".into()), name: Some("Draw on area-c-test.png".into()), ..Default::default() };
        let tree = self.tree(false).await?;
        let path = tree.find(&draw).map(|i| tree.0[i].path.clone()).ok_or("The picture button was not found")?;
        self.call(json!({ "op": "focus", "path": path })).await?;
        self.pause(250).await;
        self.key("Tab").await?;
        self.pause(250).await;
        let tree = self.tree(false).await?;
        let focused = tree.focused().map(|f| tree.0[f].label());
        let on_remove = tree.focused().is_some_and(|f| tree.matches(f, &remove));
        self.capture("focused").await?;
        self.key("Return").await?;
        let gone = self.wait_locator_gone(&remove, 750).await?;
        self.record("remove_keyboard", Some(on_remove && gone), json!({ "focused": focused, "gone": gone }),
            "Tab from the picture button, then Enter.");
        Ok(())
    }

    /// Draws with real pointer drags, checks Ctrl+Z, Esc's discard question and that Save replaces the attachment.
    async fn draw_and_save(&mut self, entry: &Entry) -> Result {
        let id = self.id.clone();
        if !self.show(&id).await? {
            return Err(format!("{UNAVAILABLE}The drawing editor did not reopen."));
        }
        let area = Locator { name: Some("Drawing area".into()), ..Default::default() };
        let rect = self.wait_locator(&area, 2000).await?.ok_or("Drawing area not found")?;
        // The chip's tooltip goes once the pointer leaves it.
        self.move_to(rect.x + rect.width * 0.9, rect.y + rect.height * 0.1).await?;
        self.pause(500).await;
        let before = self.capture("draw-before").await?;
        let drag = |this: &Self, from: (f32, f32), to: (f32, f32)| {
            let a = this.to_output(rect.x + rect.width * from.0, rect.y + rect.height * from.1);
            let b = this.to_output(rect.x + rect.width * to.0, rect.y + rect.height * to.1);
            json!({ "op": "drag", "x": a.0, "y": a.1, "tx": b.0, "ty": b.1 })
        };
        let first = drag(self, (0.3, 0.3), (0.6, 0.55));
        self.call(first).await?;
        self.pause(500).await;
        let drawn = self.capture("drawn").await?;
        let zone = [rect.x, rect.y, rect.width, rect.height];
        let diff = |this: &Self, a: &str, b: &str| {
            json!({ "op": "diffbox", "a": this.out.join(a), "b": this.out.join(b), "area": zone, "threshold": 24 })
        };
        let changed = self.call(diff(self, &before, &drawn)).await?;
        self.record("draws", Some(!changed.is_null()), json!({ "changed": changed }), "Pencil drag across the picture.");
        self.key("ctrl+z").await?;
        self.pause(400).await;
        let undone = self.capture("undone").await?;
        let left = self.call(diff(self, &before, &undone)).await?;
        self.record("undo_key", Some(left.is_null()), json!({ "left": left }), "");
        self.key("2").await?;
        let second = drag(self, (0.2, 0.7), (0.5, 0.4));
        self.call(second).await?;
        self.pause(500).await;
        let arrow = self.capture("arrow").await?;
        self.key("t").await?;
        self.click_at(rect.x + rect.width * 0.55, rect.y + rect.height * 0.75, "left").await?;
        self.pause(300).await;
        self.call(json!({ "op": "type", "text": "Look here" })).await?;
        self.key("Return").await?;
        self.pause(600).await;
        let text = self.capture("text").await?;
        let typed = self.call(diff(self, &arrow, &text)).await?;
        self.record("text_tool", Some(!typed.is_null()), json!({ "changed": typed }), "T, click, type, Enter.");
        self.key("Escape").await?;
        let discard = Locator { role: Some("button".into()), name: Some("Discard".into()), ..Default::default() };
        let asked = self.wait_locator(&discard, 750).await?.is_some();
        self.capture("discard-question").await?;
        self.record("esc_confirms", Some(asked), json!({ "asked": asked }), "");
        if asked {
            let keep = Locator { role: Some("button".into()), name: Some("Keep editing".into()), ..Default::default() };
            self.click(&keep, "left").await?;
            self.pause(300).await;
        }
        let tray = self.access(|app, _, _| app.behave_tray())?;
        self.click(&Locator { role: Some("button".into()), name: Some("Save".into()), ..Default::default() }, "left").await?;
        let closed = self.wait_hidden(entry, 4000).await?;
        self.pause(500).await;
        let after = self.access(|app, _, _| app.behave_tray())?;
        self.capture("saved").await?;
        let replaced = closed
            && after.len() == tray.len()
            && after.first().is_some_and(|(name, mime, len)| {
                name == "area-c-test.png" && mime == "image/png" && Some(len) != tray.first().map(|f| &f.2)
            });
        self.record("saves", Some(replaced), json!({ "closed": closed, "before": tray, "after": after }), "");
        Ok(())
    }

    /// The viewer decodes the file at its own size, not the conversation thumbnail.
    async fn viewer_resolution(&mut self, id: &str) -> Result {
        crate::composer::VIEWER_DECODED.store(0, std::sync::atomic::Ordering::Relaxed);
        if !self.show(id).await? {
            return Err(format!("{UNAVAILABLE}The viewer did not reopen."));
        }
        self.pause(800).await;
        let packed = crate::composer::VIEWER_DECODED.load(std::sync::atomic::Ordering::Relaxed);
        let (w, h) = (packed >> 32, packed & 0xffff_ffff);
        self.capture("full-size").await?;
        self.record("full_resolution", Some((w, h) == (2400, 1400)), json!({ "decoded": [w, h], "file": [2400, 1400] }), "");
        self.key("Escape").await?;
        self.pause(300).await;
        Ok(())
    }

    /// The main regions at a small window size must stay inside the window.
    async fn layout_check(&mut self, entry: &Entry) -> Result {
        self.capture("layout").await?;
        let tree = self.tree(false).await?;
        let window = self.viewport();
        // Recent rows scroll with the sidebar list; `recent_list` checks them.
        let mut parts: Vec<(&String, &Locator)> = entry.parts.iter().filter(|(name, _)| *name != "recent").collect();
        parts.sort_by_key(|(name, _)| *name);
        let regions: serde_json::Map<String, Value> = parts
            .into_iter()
            .map(|(name, loc)| (name.clone(), geometry(tree.rect(loc), None, window)))
            .collect();
        let missing: Vec<&String> = regions.iter().filter(|(_, g)| g["box"].is_null()).map(|(k, _)| k).collect();
        let pass = regions.values().all(|g| g["inWindow"] == true);
        let note = if missing.is_empty() { String::new() } else { format!("Not found: {missing:?}") };
        self.record("in_window", Some(pass), json!({ "window": { "width": window.0, "height": window.1 }, "regions": regions }), note);
        if std::env::var_os("TARCSWEB_BEHAVE_DUMP").is_some() {
            let dump = self.call(json!({ "op": "tree", "skip": [] })).await?;
            let _ = fs::write(self.out.join(format!("{}-tree.json", self.id)), dump.to_string());
        }
        let part = |name: &str| entry.parts.get(name).and_then(|loc| tree.rect(loc));
        if self.has("title_centred") {
            // The web centres the session title on the window.
            let offset = part("title").map(|r| r.center().0 - window.0 / 2.);
            self.record("title_centred", Some(offset.is_some_and(|d| d.abs() <= 24.)), json!({ "offset": offset }), "");
        }
        if self.has("work_fills") {
            // Web `.scard`: min(760px, 100vh - composer - 3 gaps).
            let want = 760f32.min(window.1 - 130.) - 4.;
            let height = part("work").map(|r| r.height);
            self.record("work_fills", Some(height.is_some_and(|h| h >= want)), json!({ "height": height, "min": want }), "");
        }
        if self.has("recent_list") {
            // Recent sits at the end of the sidebar list, as on the web; its last row must show whole there.
            let sidebar = part("sidebar").ok_or("No sidebar")?;
            let (x, y) = sidebar.center();
            self.move_to(x, y).await?;
            self.pause(150).await;
            self.wheel(x, y, 30).await?;
            self.pause(400).await;
            // A wheel that does not move the list is noted; the end of the list is then reached directly.
            let wheeled = self.access(|app, _, _| f32::from(app.sidebar_scroll.offset().y) < 0.)?;
            self.access(|app, _, cx| {
                let max = app.sidebar_scroll.max_offset().y;
                app.sidebar_scroll.set_offset(gpui::point(px(0.), -max));
                cx.notify();
            })?;
            self.pause(400).await;
            let tree = self.tree(false).await?;
            let found: Vec<Rect> = entry.parts.get("recent").map_or_else(Vec::new, |loc| {
                (0..tree.0.len()).filter(|&i| tree.matches(i, loc)).filter_map(|i| tree.0[i].rect()).collect()
            });
            let last_inside = found.last().is_some_and(|r| r.y >= sidebar.y && r.bottom() <= sidebar.bottom() + 1.);
            self.capture("recent").await?;
            let note = if wheeled { "" } else { "The wheel over the sidebar did not scroll its list." };
            self.record("recent_list", Some(!found.is_empty() && last_inside),
                json!({ "rows": found.len(), "lastInside": last_inside, "wheelScrolled": wheeled }), note);
        }
        Ok(())
    }

}

/// A frame's rect from the composer probe: x, y, width, height, on screen.
fn probe_rect(frame: &Value, key: &str) -> Option<[f32; 4]> {
    let a = frame[key].as_array()?;
    let mut r = [0, 1, 2, 3].map(|i| a.get(i).and_then(Value::as_f64).unwrap_or(0.) as f32);
    // The text element's bounds move with the scroll; the caret is laid out unscrolled.
    let scroll = frame["scroll"].as_f64().unwrap_or(0.) as f32;
    match key {
        "text" => r[1] -= scroll,
        "caret" => r[1] += scroll,
        _ => {}
    }
    Some(r)
}

/// Web `.input textarea`: field-sizing content, min 48px and line 24px scaled by --ts, max 208px.
fn web_textarea(rows: usize, ts: f32) -> f32 {
    (rows as f32 * 24. * ts).clamp(48. * ts, 208.)
}

// Long drafts: each frame keeps the text inside the box, sized for its rows (composer.long-draft).
impl Runner<'_> {
    fn probe_frames(&mut self) -> Vec<Value> {
        crate::composer::FRAME_PROBE.lock().ok().and_then(|mut p| p.as_mut().map(std::mem::take)).unwrap_or_default()
    }

    /// Runs one edit and keeps every frame it painted. Only Shift+Return is pressed: Return sends.
    async fn draft_step(&mut self, log: &mut Vec<Value>, label: String, keys: &[&str], text: Option<String>) -> Result {
        self.probe_frames();
        for key in keys {
            self.key(key).await?;
        }
        if let Some(text) = text {
            self.call(json!({ "op": "type", "text": text })).await?;
        }
        self.pause(260).await;
        let frames = self.probe_frames();
        log.push(json!({ "step": label, "frames": frames }));
        Ok(())
    }

    async fn long_draft(&mut self) -> Result {
        use crate::theme::TextScale;
        let composer = Locator { role: Some("entry".into()), name: Some("Message".into()), ..Default::default() };
        let start = self.access(|app, _, _| app.text_scale)?;
        *crate::composer::FRAME_PROBE.lock().map_err(|e| e.to_string())? = Some(Vec::new());
        let (mut outside, mut lag, mut hidden, mut growth, mut maxed, mut centered) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for (scale, name) in [(TextScale::Medium, "medium"), (TextScale::ExtraLarge, "xl")] {
            self.access(move |app, _, cx| {
                app.text_scale = scale;
                cx.notify();
            })?;
            self.pause(300).await;
            self.clear_composer().await?;
            self.click(&composer, "left").await?;
            self.pause(250).await;
            let ts = scale.multiplier();
            let mut log = Vec::new();
            // One short line sits in the pill, centred like the web's grid row.
            self.draft_step(&mut log, format!("{name}-pill"), &[], Some("Short line".into())).await?;
            self.capture(&format!("{name}-pill")).await?;
            if let Some(last) = log.last().and_then(|s| s["frames"].as_array()).and_then(|f| f.last()).cloned()
                && let (Some(b), Some(c)) = (probe_rect(&last, "box"), probe_rect(&last, "caret"))
            {
                let dy = (c[1] + c[3] / 2.) - (b[1] + b[3] / 2.);
                centered.push(json!({ "scale": name, "dy": dy, "box": b, "caret": c }));
            }
            for line in 2..=16 {
                let text = format!("Line {line} of a long dictated draft");
                self.draft_step(&mut log, format!("{name}-newline-{line}"), &["shift+Return"], None).await?;
                self.draft_step(&mut log, format!("{name}-type-{line}"), &[], Some(text)).await?;
                if matches!(line, 3 | 9 | 16) {
                    self.capture(&format!("{name}-{line}-lines")).await?;
                }
            }
            self.draft_step(&mut log, format!("{name}-top"), &["ctrl+Home"], None).await?;
            self.capture(&format!("{name}-caret-top")).await?;
            self.draft_step(&mut log, format!("{name}-bottom"), &["ctrl+End"], None).await?;
            let (w, h) = self.viewport();
            self.probe_frames();
            self.resize((w - 420.).max(720.), h).await?;
            self.capture(&format!("{name}-narrow")).await?;
            log.push(json!({ "step": format!("{name}-narrow"), "frames": self.probe_frames() }));
            self.resize(w, h).await?;
            log.push(json!({ "step": format!("{name}-wide"), "frames": self.probe_frames() }));
            self.click(&composer, "left").await?;
            self.draft_step(&mut log, format!("{name}-end"), &["ctrl+End"], None).await?;
            // Dictation inserts without a key event; the box must follow in the same frame.
            for n in 0..3 {
                self.probe_frames();
                self.access(move |app, window, cx| {
                    app.composer.update(cx, |editor, cx| {
                        editor.replace(format!("\nDictated words {n} land here without a key press"), window, cx)
                    })
                })?;
                self.pause(260).await;
                log.push(json!({ "step": format!("{name}-dictated-{n}"), "frames": self.probe_frames() }));
            }
            self.draft_step(&mut log, format!("{name}-undictate"), &["ctrl+z", "ctrl+z", "ctrl+z"], None).await?;
            self.capture(&format!("{name}-after-dictation")).await?;
            for line in (2..=16).rev() {
                self.draft_step(&mut log, format!("{name}-delete-{line}"), &["shift+Home", "BackSpace", "BackSpace"], None).await?;
                if line == 9 {
                    self.capture(&format!("{name}-deleted-to-8")).await?;
                }
            }
            let mut settled: Vec<(usize, f32, f32)> = Vec::new();
            for step in &log {
                let frames = step["frames"].as_array().cloned().unwrap_or_default();
                let Some(last) = frames.last() else { continue };
                let (Some(lb), Some(lt)) = (probe_rect(last, "box"), probe_rect(last, "text")) else { continue };
                let last_rows = last["rows"].as_u64().unwrap_or(0) as usize;
                if !step["step"].as_str().unwrap_or("").contains("narrow") {
                    settled.push((last_rows, lb[3], lt[3]));
                }
                for (i, f) in frames.iter().enumerate() {
                    let (Some(b), Some(t)) = (probe_rect(f, "box"), probe_rect(f, "text")) else { continue };
                    let at = json!({ "scale": name, "step": step["step"], "frame": i, "of": frames.len(), "rows": f["rows"], "box": b, "text": t });
                    if t[1] < b[1] - 0.5 || t[1] + t[3] > b[1] + b[3] + 0.5 {
                        outside.push(at.clone());
                    }
                    if f["rows"].as_u64() == Some(last_rows as u64) && f["len"] == last["len"]
                        && ((b[3] - lb[3]).abs() > 0.5 || (t[3] - lt[3]).abs() > 0.5)
                    {
                        lag.push(at.clone());
                    }
                    if let Some(c) = probe_rect(f, "caret")
                        && f["len"] == last["len"]
                        && (c[1] < t[1] - 1. || c[1] + c[3] > t[1] + t[3] + 1.)
                    {
                        hidden.push(json!({ "at": at, "caret": c }));
                    }
                }
            }
            // Box growth per row against the web textarea's, from the settled frame of each edit.
            let mut by_rows: std::collections::BTreeMap<usize, (f32, f32)> = std::collections::BTreeMap::new();
            for (rows, b, t) in settled {
                by_rows.entry(rows).or_insert((b, t));
            }
            let rows: Vec<_> = by_rows.iter().map(|(r, (b, t))| (*r, *b, *t)).collect();
            for pair in rows.windows(2) {
                let ((r0, b0, _), (r1, b1, _)) = (pair[0], pair[1]);
                if r1 != r0 + 1 || r0 < 2 {
                    continue;
                }
                let web = web_textarea(r1, ts) - web_textarea(r0, ts);
                // GPUI rounds the line height to whole pixels, so the row that reaches 208px may differ by the drift.
                let capping = web_textarea(r1, ts) >= 208. || b1 - b0 < (24. * ts).round() - 0.5 && b1 - b0 > 0.5;
                let ok = (b1 - b0 - web).abs() <= 1. || capping;
                growth.push(json!({ "scale": name, "rows": r1, "native": b1 - b0, "web": web, "capping": capping, "ok": ok }));
            }
            if let Some((r, b, t)) = rows.last().copied() {
                maxed.push(json!({ "scale": name, "rows": r, "box": b, "text": t, "web": web_textarea(r, ts) }));
            }
            fs::write(self.out.join(format!("{}-{name}-frames.json", self.id)), serde_json::to_string(&log).unwrap_or_default())
                .map_err(|e| e.to_string())?;
        }
        *crate::composer::FRAME_PROBE.lock().map_err(|e| e.to_string())? = None;
        self.access(move |app, _, cx| {
            app.text_scale = start;
            cx.notify();
        })?;
        self.clear_composer().await?;
        let few = |v: &Vec<Value>| v.iter().take(8).cloned().collect::<Vec<_>>();
        self.record("stays_inside", Some(outside.is_empty()), json!({ "count": outside.len(), "first": few(&outside) }), "");
        self.record("no_lag_frame", Some(lag.is_empty()), json!({ "count": lag.len(), "first": few(&lag) }), "");
        self.record("caret_visible", Some(hidden.is_empty()), json!({ "count": hidden.len(), "first": few(&hidden) }), "");
        let grows = !growth.is_empty() && growth.iter().all(|g| g["ok"] == true);
        self.record("grows_like_web", Some(grows), json!({ "steps": growth }), "");
        let capped = maxed.iter().all(|m| (m["text"].as_f64().unwrap_or(0.) - m["web"].as_f64().unwrap_or(0.)).abs() <= 1.);
        self.record("max_then_scroll", Some(!maxed.is_empty() && capped), json!({ "max": maxed }), "");
        let centre = centered.len() == 2 && centered.iter().all(|c| c["dy"].as_f64().is_some_and(|dy| dy.abs() <= 1.));
        self.record("pill_centered", Some(centre), json!({ "pill": centered }), "");
        Ok(())
    }
}
