// Generated from server/protocol.ts and its wire imports by desktop/scripts/generate-protocol.mjs.
use super::{LiteralBool, LiteralInt, RTCPeerConnectionState, SeqEvent};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
pub enum Status {
    #[serde(rename = "working")]
    Working,
    #[default]
    #[serde(rename = "idle")]
    Idle,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DockState {
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "done")]
    Done,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Mode {
    #[serde(rename = "default")]
    Default,
    #[serde(rename = "acceptEdits")]
    AcceptEdits,
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "auto")]
    Auto,
    #[serde(rename = "bypassPermissions")]
    BypassPermissions,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Effort {
    #[serde(rename = "low")]
    Low,
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "high")]
    High,
    #[serde(rename = "xhigh")]
    Xhigh,
    #[serde(rename = "max")]
    Max,
    #[serde(rename = "ultra")]
    Ultra,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClaudeEffort {
    #[serde(rename = "low")]
    Low,
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "high")]
    High,
    #[serde(rename = "xhigh")]
    Xhigh,
    #[serde(rename = "max")]
    Max,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum Provider {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    Opencode,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Caps {
    #[serde(rename = "remote")]
    pub remote: bool,
    #[serde(rename = "mcpMenu")]
    pub mcp_menu: bool,
    #[serde(rename = "slash")]
    pub slash: bool,
    #[serde(rename = "voiceInput")]
    pub voice_input: bool,
    #[serde(rename = "handoff")]
    pub handoff: bool,
    #[serde(rename = "deepExplain")]
    pub deep_explain: bool,
    #[serde(rename = "branch")]
    pub branch: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CodexSpeed {
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "fast")]
    Fast,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Settings {
    #[serde(rename = "mode")]
    pub mode: Mode,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "effort")]
    pub effort: Effort,
    #[serde(rename = "speed", skip_serializing_if = "Option::is_none")]
    pub speed: Option<CodexSpeed>,
    #[serde(rename = "codexAgentSpeed", skip_serializing_if = "Option::is_none")]
    pub codex_agent_speed: Option<CodexSpeed>,
    #[serde(rename = "advisor", skip_serializing_if = "Option::is_none")]
    pub advisor: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AdvisorState {
    #[serde(rename = "consulting")]
    Consulting,
    #[serde(rename = "reviewed")]
    Reviewed,
    #[serde(rename = "declined")]
    Declined,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AdvisorUsage {
    #[serde(rename = "input")]
    pub input: f64,
    #[serde(rename = "output")]
    pub output: f64,
    #[serde(rename = "costUsd", deserialize_with = "Option::deserialize")]
    pub cost_usd: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AdvisorBilling {
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "credits")]
    Credits,
    #[serde(untagged)]
    Unknown(String),
}

pub type ProviderDefaults = BTreeMap<Provider, Settings>;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaudeModel {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "alias")]
    pub alias: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "efforts")]
    pub efforts: Vec<Effort>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ReplyStyle {
    #[serde(rename = "stretch")]
    Stretch,
    #[serde(rename = "summary")]
    Summary,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct StretchSeen {
    #[serde(rename = "opened")]
    pub opened: Vec<String>,
    #[serde(rename = "unopened")]
    pub unopened: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ConnectStatus {
    #[serde(rename = "cli", deserialize_with = "Option::deserialize")]
    pub cli: Option<ConnectStatusCli>,
    #[serde(rename = "loggedIn")]
    pub logged_in: bool,
    #[serde(rename = "method", deserialize_with = "Option::deserialize")]
    pub method: Option<String>,
    #[serde(rename = "email", deserialize_with = "Option::deserialize")]
    pub email: Option<String>,
    #[serde(rename = "plan", deserialize_with = "Option::deserialize")]
    pub plan: Option<String>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "checkedAt")]
    pub checked_at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ConnectStatusCli {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "version", deserialize_with = "Option::deserialize")]
    pub version: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaudeSharing {
    #[serde(rename = "instructions")]
    pub instructions: bool,
    #[serde(rename = "skills")]
    pub skills: bool,
    #[serde(rename = "agentsCommands")]
    pub agents_commands: bool,
    #[serde(rename = "hooks")]
    pub hooks: bool,
    #[serde(rename = "mcp")]
    pub mcp: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaudeAccountView {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "folders")]
    pub folders: Vec<String>,
    #[serde(rename = "stayInside")]
    pub stay_inside: bool,
    #[serde(rename = "sharing")]
    pub sharing: ClaudeSharing,
    #[serde(rename = "loggedIn", deserialize_with = "Option::deserialize")]
    pub logged_in: Option<bool>,
    #[serde(rename = "email", deserialize_with = "Option::deserialize")]
    pub email: Option<String>,
    #[serde(rename = "plan", deserialize_with = "Option::deserialize")]
    pub plan: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct ClaudeAccountPatch {
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "folders", skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<String>>,
    #[serde(rename = "stayInside", skip_serializing_if = "Option::is_none")]
    pub stay_inside: Option<bool>,
    #[serde(rename = "sharing", skip_serializing_if = "Option::is_none")]
    pub sharing: Option<ClaudeSharing>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LoginState {
    #[serde(rename = "state")]
    pub state: LoginStateState,
    #[serde(rename = "url", deserialize_with = "Option::deserialize")]
    pub url: Option<String>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LoginStateState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "verifying")]
    Verifying,
    #[serde(rename = "signing-out")]
    SigningOut,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexLimitWindow {
    #[serde(rename = "usedPercent")]
    pub used_percent: f64,
    #[serde(rename = "windowMins", deserialize_with = "Option::deserialize")]
    pub window_mins: Option<f64>,
    #[serde(rename = "resetsAt", deserialize_with = "Option::deserialize")]
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexStatus {
    #[serde(rename = "installed")]
    pub installed: bool,
    #[serde(rename = "version", deserialize_with = "Option::deserialize")]
    pub version: Option<String>,
    #[serde(rename = "versionOk")]
    pub version_ok: bool,
    #[serde(rename = "testedVersion")]
    pub tested_version: String,
    #[serde(rename = "signedIn")]
    pub signed_in: bool,
    #[serde(rename = "method", deserialize_with = "Option::deserialize")]
    pub method: Option<CodexStatusMethod>,
    #[serde(rename = "email", deserialize_with = "Option::deserialize")]
    pub email: Option<String>,
    #[serde(rename = "plan", deserialize_with = "Option::deserialize")]
    pub plan: Option<String>,
    #[serde(rename = "limits", deserialize_with = "Option::deserialize")]
    pub limits: Option<CodexStatusLimits>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "checkedAt")]
    pub checked_at: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CodexStatusMethod {
    #[serde(rename = "chatgpt")]
    Chatgpt,
    #[serde(rename = "apiKey")]
    ApiKey,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexStatusLimits {
    #[serde(rename = "primary", deserialize_with = "Option::deserialize")]
    pub primary: Option<CodexLimitWindow>,
    #[serde(rename = "secondary", deserialize_with = "Option::deserialize")]
    pub secondary: Option<CodexLimitWindow>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CodexLoginFlow {
    #[serde(rename = "browser")]
    Browser,
    #[serde(rename = "device")]
    Device,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexLoginState {
    #[serde(rename = "state")]
    pub state: CodexLoginStateState,
    #[serde(rename = "flow", deserialize_with = "Option::deserialize")]
    pub flow: Option<CodexLoginFlow>,
    #[serde(rename = "url", deserialize_with = "Option::deserialize")]
    pub url: Option<String>,
    #[serde(rename = "code", deserialize_with = "Option::deserialize")]
    pub code: Option<String>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CodexLoginStateState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "signing-out")]
    SigningOut,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexModel {
    #[serde(rename = "serviceTiers", skip_serializing_if = "Option::is_none")]
    pub service_tiers: Option<Vec<CodexModelServiceTiersItem>>,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "isDefault")]
    pub is_default: bool,
    #[serde(rename = "efforts")]
    pub efforts: Vec<String>,
    #[serde(rename = "defaultEffort")]
    pub default_effort: String,
    #[serde(rename = "multiAgent", deserialize_with = "Option::deserialize")]
    pub multi_agent: Option<CodexModelMultiAgent>,
    #[serde(rename = "images")]
    pub images: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CodexModelServiceTiersItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CodexModelMultiAgent {
    #[serde(rename = "v1")]
    V1,
    #[serde(rename = "v2")]
    V2,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ConfigLanguage {
    #[serde(rename = "en")]
    En,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PerfProfile {
    #[serde(rename = "standard")]
    Standard,
    #[serde(rename = "lite")]
    Lite,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserChoice {
    #[serde(rename = "background")]
    Background,
    #[serde(rename = "chrome")]
    Chrome,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserDefault {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "background")]
    Background,
    #[serde(rename = "chrome")]
    Chrome,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum VisualWhere {
    #[serde(rename = "here")]
    Here,
    #[serde(rename = "background")]
    Background,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum VisualBuild {
    #[serde(rename = "ask")]
    Ask,
    #[serde(rename = "here")]
    Here,
    #[serde(rename = "background")]
    Background,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum VisualKind {
    #[serde(rename = "render_ui")]
    RenderUi,
    #[serde(rename = "ask_prototype")]
    AskPrototype,
    #[serde(rename = "replay")]
    Replay,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VisualModeSpec {
    #[serde(rename = "visual")]
    pub visual: VisualKind,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "figure", skip_serializing_if = "Option::is_none")]
    pub figure: Option<bool>,
    #[serde(rename = "fixed", skip_serializing_if = "Option::is_none")]
    pub fixed: Option<VisualWhere>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VisualModeAnswer {
    #[serde(rename = "where")]
    pub r#where: VisualWhere,
    #[serde(rename = "remember")]
    pub remember: bool,
    #[serde(rename = "figure", skip_serializing_if = "Option::is_none")]
    pub figure: Option<bool>,
    #[serde(rename = "saved", skip_serializing_if = "Option::is_none")]
    pub saved: Option<bool>,
    #[serde(rename = "saveError", skip_serializing_if = "Option::is_none")]
    pub save_error: Option<String>,
    #[serde(rename = "skipped", skip_serializing_if = "Option::is_none")]
    pub skipped: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MachineFacts {
    #[serde(rename = "totalMemory")]
    pub total_memory: f64,
    #[serde(rename = "constrainedMemory", deserialize_with = "Option::deserialize")]
    pub constrained_memory: Option<f64>,
    #[serde(rename = "freeMemory", deserialize_with = "Option::deserialize")]
    pub free_memory: Option<f64>,
    #[serde(rename = "cpus")]
    pub cpus: f64,
    #[serde(rename = "cpuModel", deserialize_with = "Option::deserialize")]
    pub cpu_model: Option<String>,
    #[serde(rename = "platform")]
    pub platform: String,
    #[serde(rename = "arch")]
    pub arch: String,
    #[serde(rename = "wsl")]
    pub wsl: bool,
    #[serde(rename = "rosetta")]
    pub rosetta: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SettingsView {
    #[serde(rename = "groupAutoCleanup")]
    pub group_auto_cleanup: bool,
    #[serde(rename = "linkRelay", skip_serializing_if = "Option::is_none")]
    pub link_relay: Option<String>,
    #[serde(rename = "linkRelayForced", skip_serializing_if = "Option::is_none")]
    pub link_relay_forced: Option<bool>,
    #[serde(rename = "commander", skip_serializing_if = "Option::is_none")]
    pub commander: Option<bool>,
    #[serde(rename = "language")]
    pub language: ConfigLanguage,
    #[serde(rename = "ntfy", deserialize_with = "Option::deserialize")]
    pub ntfy: Option<SettingsViewNtfy>,
    #[serde(rename = "handoffAt", deserialize_with = "Option::deserialize")]
    pub handoff_at: Option<f64>,
    #[serde(rename = "youShouldKnow")]
    pub you_should_know: bool,
    #[serde(rename = "claimAutoCheck", skip_serializing_if = "Option::is_none")]
    pub claim_auto_check: Option<bool>,
    #[serde(rename = "claimCheckers", skip_serializing_if = "Option::is_none")]
    pub claim_checkers: Option<Vec<ClaimChecker>>,
    #[serde(rename = "claimCheck", skip_serializing_if = "Option::is_none")]
    pub claim_check: Option<bool>,
    #[serde(rename = "idleHandoff", skip_serializing_if = "Option::is_none")]
    pub idle_handoff: Option<bool>,
    #[serde(rename = "codeMode", skip_serializing_if = "Option::is_none")]
    pub code_mode: Option<bool>,
    #[serde(rename = "codeHookRewrites", skip_serializing_if = "Option::is_none")]
    pub code_hook_rewrites: Option<bool>,
    #[serde(rename = "tutor", skip_serializing_if = "Option::is_none")]
    pub tutor: Option<bool>,
    #[serde(rename = "showReasoning", skip_serializing_if = "Option::is_none")]
    pub show_reasoning: Option<bool>,
    #[serde(rename = "keepAwake", skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<bool>,
    #[serde(rename = "perf", deserialize_with = "Option::deserialize")]
    pub perf: Option<PerfProfile>,
    #[serde(rename = "perfForced")]
    pub perf_forced: bool,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "defaults", skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Settings>,
    #[serde(rename = "providerDefaults", skip_serializing_if = "Option::is_none")]
    pub provider_defaults: Option<ProviderDefaults>,
    #[serde(rename = "browserDefault", skip_serializing_if = "Option::is_none")]
    pub browser_default: Option<BrowserDefault>,
    #[serde(
        rename = "callVoice",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub call_voice: Option<Option<CallVoice>>,
    #[serde(rename = "recapRenderer", skip_serializing_if = "Option::is_none")]
    pub recap_renderer: Option<SettingsViewRecapRenderer>,
    #[serde(
        rename = "recapVoice",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub recap_voice: Option<Option<CallVoice>>,
    #[serde(rename = "visualBuild", skip_serializing_if = "Option::is_none")]
    pub visual_build: Option<VisualBuild>,
    #[serde(rename = "openMode", skip_serializing_if = "Option::is_none")]
    pub open_mode: Option<OpenMode>,
    #[serde(rename = "askEngine", skip_serializing_if = "Option::is_none")]
    pub ask_engine: Option<bool>,
    #[serde(rename = "engines", skip_serializing_if = "Option::is_none")]
    pub engines: Option<Vec<EngineInfo>>,
    #[serde(rename = "shell", skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellInfo>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SettingsViewNtfy {
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "server")]
    pub server: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SettingsViewRecapRenderer {
    #[serde(rename = "kokoro")]
    Kokoro,
    #[serde(rename = "codex")]
    Codex,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum OpenMode {
    #[serde(rename = "desktop")]
    Desktop,
    #[serde(rename = "chrome-app")]
    ChromeApp,
    #[serde(rename = "chrome-tab")]
    ChromeTab,
    #[serde(rename = "native")]
    Native,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct EngineInfo {
    #[serde(rename = "mode")]
    pub mode: OpenMode,
    #[serde(rename = "available")]
    pub available: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ShellInfo {
    #[serde(rename = "kind")]
    pub kind: ShellInfoKind,
    #[serde(rename = "os")]
    pub os: ShellInfoOs,
    #[serde(rename = "chrome", deserialize_with = "Option::deserialize")]
    pub chrome: Option<String>,
    #[serde(rename = "voiceHelper", skip_serializing_if = "Option::is_none")]
    pub voice_helper: Option<ShellInfoVoiceHelper>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ShellInfoKind {
    #[serde(rename = "tauri")]
    Tauri,
    #[serde(rename = "service")]
    Service,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ShellInfoOs {
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "mac")]
    Mac,
    #[serde(rename = "windows")]
    Windows,
    #[serde(rename = "other")]
    Other,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ShellInfoVoiceHelper {
    #[serde(rename = "available")]
    pub available: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<ShellInfoVoiceHelperReason>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ShellInfoVoiceHelperReason {
    #[serde(rename = "chrome-missing")]
    ChromeMissing,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SettingsPatch {
    #[serde(rename = "linkRelay", skip_serializing_if = "Option::is_none")]
    pub link_relay: Option<String>,
    #[serde(rename = "showReasoning", skip_serializing_if = "Option::is_none")]
    pub show_reasoning: Option<bool>,
    #[serde(rename = "providerDefaults", skip_serializing_if = "Option::is_none")]
    pub provider_defaults: Option<BTreeMap<Provider, Settings>>,
    #[serde(rename = "claimAutoCheck", skip_serializing_if = "Option::is_none")]
    pub claim_auto_check: Option<bool>,
    #[serde(rename = "claimCheckers", skip_serializing_if = "Option::is_none")]
    pub claim_checkers: Option<Vec<ClaimChecker>>,
    #[serde(rename = "groupAutoCleanup", skip_serializing_if = "Option::is_none")]
    pub group_auto_cleanup: Option<bool>,
    #[serde(rename = "commander", skip_serializing_if = "Option::is_none")]
    pub commander: Option<bool>,
    #[serde(rename = "language", skip_serializing_if = "Option::is_none")]
    pub language: Option<ConfigLanguage>,
    #[serde(rename = "ntfy", skip_serializing_if = "Option::is_none")]
    pub ntfy: Option<bool>,
    #[serde(rename = "handoffAt", skip_serializing_if = "Option::is_none")]
    pub handoff_at: Option<SettingsPatchHandoffAt>,
    #[serde(rename = "idleHandoff", skip_serializing_if = "Option::is_none")]
    pub idle_handoff: Option<bool>,
    #[serde(rename = "codeMode", skip_serializing_if = "Option::is_none")]
    pub code_mode: Option<bool>,
    #[serde(rename = "codeHookRewrites", skip_serializing_if = "Option::is_none")]
    pub code_hook_rewrites: Option<bool>,
    #[serde(rename = "tutor", skip_serializing_if = "Option::is_none")]
    pub tutor: Option<bool>,
    #[serde(rename = "keepAwake", skip_serializing_if = "Option::is_none")]
    pub keep_awake: Option<bool>,
    #[serde(rename = "youShouldKnow", skip_serializing_if = "Option::is_none")]
    pub you_should_know: Option<bool>,
    #[serde(rename = "claimCheck", skip_serializing_if = "Option::is_none")]
    pub claim_check: Option<bool>,
    #[serde(rename = "perf", skip_serializing_if = "Option::is_none")]
    pub perf: Option<PerfProfile>,
    #[serde(rename = "browserAgents", skip_serializing_if = "Option::is_none")]
    pub browser_agents: Option<bool>,
    #[serde(rename = "defaults", skip_serializing_if = "Option::is_none")]
    pub defaults: Option<Settings>,
    #[serde(rename = "browserDefault", skip_serializing_if = "Option::is_none")]
    pub browser_default: Option<BrowserDefault>,
    #[serde(
        rename = "callVoice",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub call_voice: Option<Option<CallVoice>>,
    #[serde(rename = "visualBuild", skip_serializing_if = "Option::is_none")]
    pub visual_build: Option<VisualBuild>,
    #[serde(rename = "recapRenderer", skip_serializing_if = "Option::is_none")]
    pub recap_renderer: Option<SettingsPatchRecapRenderer>,
    #[serde(
        rename = "recapVoice",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub recap_voice: Option<Option<CallVoice>>,
    #[serde(rename = "openMode", skip_serializing_if = "Option::is_none")]
    pub open_mode: Option<OpenMode>,
    #[serde(rename = "askEngine", skip_serializing_if = "Option::is_none")]
    pub ask_engine: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum SettingsPatchHandoffAt {
    Case1(f64),
    Case2(LiteralBool<false>),
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SettingsPatchRecapRenderer {
    #[serde(rename = "kokoro")]
    Kokoro,
    #[serde(rename = "codex")]
    Codex,
    #[serde(untagged)]
    Unknown(String),
}

pub type CallVoice = String;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum VoiceAudioMessage {
    #[serde(rename = "voice-audio")]
    VoiceAudio(VoiceAudioMessageVoiceAudio),
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(VoiceAudioMessage);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "state")]
pub enum VoiceAudioMessageVoiceAudio {
    #[serde(rename = "start")]
    Start {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "voice", deserialize_with = "Option::deserialize")]
        voice: Option<String>,
        #[serde(rename = "token")]
        token: String,
        #[serde(rename = "timeoutMs")]
        timeout_ms: f64,
        #[serde(rename = "maxBytes")]
        max_bytes: f64,
        #[serde(rename = "tailMs")]
        tail_ms: f64,
    },
    #[serde(rename = "answer")]
    Answer {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "sdp")]
        sdp: String,
    },
    #[serde(rename = "stop")]
    Stop {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(VoiceAudioMessageVoiceAudio);

pub type DiffLine = (DiffLineValueField1, String);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DiffLineValueField1 {
    #[serde(rename = "-")]
    Remove,
    #[serde(rename = "+")]
    Add,
    #[serde(rename = " ")]
    Context,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DiffDetail {
    #[serde(rename = "kind")]
    pub kind: DiffDetailKind,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "lines")]
    pub lines: Vec<DiffLine>,
    #[serde(rename = "more")]
    pub more: f64,
    #[serde(rename = "created")]
    pub created: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DiffDetailKind {
    #[serde(rename = "diff")]
    Diff,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ChartType {
    #[serde(rename = "bar")]
    Bar,
    #[serde(rename = "line")]
    Line,
    #[serde(rename = "area")]
    Area,
    #[serde(rename = "stat")]
    Stat,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChartSpec {
    #[serde(rename = "type")]
    pub r#type: ChartType,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "unit")]
    pub unit: String,
    #[serde(rename = "labels")]
    pub labels: Vec<String>,
    #[serde(rename = "series")]
    pub series: Vec<ChartSpecSeriesItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChartSpecSeriesItem {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "values")]
    pub values: Vec<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum Align {
    #[serde(rename = "left")]
    Left,
    #[serde(rename = "right")]
    Right,
    #[serde(rename = "center")]
    Center,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TableSpec {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "columns")]
    pub columns: Vec<String>,
    #[serde(rename = "rows")]
    pub rows: Vec<Vec<String>>,
    #[serde(rename = "align")]
    pub align: Vec<Align>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum StepStatus {
    #[serde(rename = "todo")]
    Todo,
    #[serde(rename = "doing")]
    Doing,
    #[serde(rename = "done")]
    Done,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanSpec {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "steps")]
    pub steps: Vec<PlanSpecStepsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PlanSpecStepsItem {
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "status")]
    pub status: StepStatus,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChoiceSpec {
    #[serde(rename = "question")]
    pub question: String,
    #[serde(rename = "options")]
    pub options: Vec<ChoiceSpecOptionsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChoiceSpecOptionsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "description")]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RoundKind {
    #[serde(rename = "choice")]
    Choice,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "number")]
    Number,
    #[serde(rename = "path")]
    Path,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoundQuestion {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "setup")]
    pub setup: String,
    #[serde(rename = "options")]
    pub options: Vec<RoundQuestionOptionsItem>,
    #[serde(rename = "recommended", deserialize_with = "Option::deserialize")]
    pub recommended: Option<f64>,
    #[serde(rename = "why")]
    pub why: String,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<RoundKind>,
    #[serde(rename = "placeholder", skip_serializing_if = "Option::is_none")]
    pub placeholder: Option<String>,
    #[serde(rename = "suggested", skip_serializing_if = "Option::is_none")]
    pub suggested: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoundQuestionOptionsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "description")]
    pub description: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoundSpec {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "questions")]
    pub questions: Vec<RoundQuestion>,
    #[serde(rename = "visual", skip_serializing_if = "Option::is_none")]
    pub visual: Option<RoundSpecVisual>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoundSpecVisual {
    #[serde(rename = "html")]
    pub html: String,
    #[serde(rename = "width")]
    pub width: f64,
    #[serde(rename = "height")]
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RoundPick {
    #[serde(rename = "option", deserialize_with = "Option::deserialize")]
    pub option: Option<f64>,
    #[serde(rename = "note")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PracticePhase {
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "open")]
    Open,
    #[serde(rename = "closing")]
    Closing,
    #[serde(rename = "closed")]
    Closed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PracticeDash {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "answered")]
    Answered,
    #[serde(rename = "returning")]
    Returning,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PracticeMark {
    #[serde(rename = "understood")]
    Understood,
    #[serde(rename = "again")]
    Again,
    #[serde(rename = "not-yet")]
    NotYet,
    #[serde(rename = "skipped")]
    Skipped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeItemView {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "question")]
    pub question: String,
    #[serde(rename = "options")]
    pub options: Vec<String>,
    #[serde(rename = "figure")]
    pub figure: PracticeItemViewFigure,
    #[serde(rename = "hints")]
    pub hints: Vec<String>,
    #[serde(rename = "cue")]
    pub cue: String,
    #[serde(rename = "missed")]
    pub missed: Vec<f64>,
    #[serde(rename = "picked", skip_serializing_if = "Option::is_none")]
    pub picked: Option<PracticeItemViewPicked>,
    #[serde(rename = "rule", skip_serializing_if = "Option::is_none")]
    pub rule: Option<String>,
    #[serde(rename = "returning")]
    pub returning: bool,
    #[serde(rename = "teach", skip_serializing_if = "Option::is_none")]
    pub teach: Option<String>,
    #[serde(rename = "assisted")]
    pub assisted: bool,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeItemViewFigure {
    #[serde(rename = "html")]
    pub html: String,
    #[serde(rename = "width")]
    pub width: f64,
    #[serde(rename = "height")]
    pub height: f64,
    #[serde(rename = "alt")]
    pub alt: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeItemViewPicked {
    #[serde(rename = "option")]
    pub option: f64,
    #[serde(rename = "right")]
    pub right: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeClosing {
    #[serde(rename = "rows")]
    pub rows: Vec<PracticeClosingRowsItem>,
    #[serde(rename = "unsolved")]
    pub unsolved: Vec<PracticeClosingUnsolvedItem>,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "saved", skip_serializing_if = "Option::is_none")]
    pub saved: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeClosingRowsItem {
    #[serde(rename = "concept")]
    pub concept: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "mark")]
    pub mark: PracticeMark,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeClosingUnsolvedItem {
    #[serde(rename = "question")]
    pub question: String,
    #[serde(rename = "answer")]
    pub answer: String,
    #[serde(rename = "explain")]
    pub explain: String,
    #[serde(rename = "review")]
    pub review: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeView {
    #[serde(rename = "blockId")]
    pub block_id: String,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "concepts")]
    pub concepts: Vec<PracticeViewConceptsItem>,
    #[serde(rename = "lang")]
    pub lang: String,
    #[serde(rename = "mode")]
    pub mode: PracticeViewMode,
    #[serde(rename = "phase")]
    pub phase: PracticePhase,
    #[serde(rename = "dashes")]
    pub dashes: Vec<PracticeViewDashesItem>,
    #[serde(rename = "step", skip_serializing_if = "Option::is_none")]
    pub step: Option<PracticeViewStep>,
    #[serde(rename = "item", skip_serializing_if = "Option::is_none")]
    pub item: Option<PracticeItemView>,
    #[serde(rename = "closing", skip_serializing_if = "Option::is_none")]
    pub closing: Option<PracticeClosing>,
    #[serde(rename = "startedAt")]
    pub started_at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeViewConceptsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PracticeViewMode {
    #[serde(rename = "practice")]
    Practice,
    #[serde(rename = "check")]
    Check,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeViewDashesItem {
    #[serde(rename = "state")]
    pub state: PracticeDash,
    #[serde(rename = "current")]
    pub current: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PracticeViewStep {
    #[serde(rename = "n")]
    pub n: f64,
    #[serde(rename = "stage", deserialize_with = "Option::deserialize")]
    pub stage: Option<PracticeViewStepStage>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum PracticeViewStepStage {
    Case1(LiteralInt<0>),
    Case2(LiteralInt<1>),
    Case3(LiteralInt<2>),
    Unknown(Value),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProtoAnswer {
    #[serde(rename = "values")]
    pub values: BTreeMap<String, Value>,
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "dropped", skip_serializing_if = "Option::is_none")]
    pub dropped: Option<Vec<String>>,
    #[serde(rename = "variant", skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    #[serde(rename = "comments", skip_serializing_if = "Option::is_none")]
    pub comments: Option<Vec<ProtoComment>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProtoComment {
    #[serde(rename = "variant", skip_serializing_if = "Option::is_none")]
    pub variant: Option<String>,
    #[serde(rename = "on")]
    pub on: String,
    #[serde(rename = "selector")]
    pub selector: String,
    #[serde(rename = "text")]
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChecklistSpec {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "items")]
    pub items: Vec<ChecklistSpecItemsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChecklistSpecItemsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "recommended")]
    pub recommended: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChecklistAnswer {
    #[serde(rename = "ticked")]
    pub ticked: Vec<f64>,
    #[serde(rename = "note")]
    pub note: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "kind")]
pub enum RichDetail {
    #[serde(rename = "visual")]
    Visual {
        #[serde(rename = "html")]
        html: String,
        #[serde(rename = "width")]
        width: f64,
        #[serde(rename = "height")]
        height: f64,
        #[serde(rename = "durationMs")]
        duration_ms: f64,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "interactive")]
        interactive: bool,
        #[serde(rename = "wrote", skip_serializing_if = "Option::is_none")]
        wrote: Option<f64>,
    },
    #[serde(rename = "prototype")]
    Prototype {
        #[serde(rename = "html")]
        html: String,
        #[serde(rename = "width")]
        width: f64,
        #[serde(rename = "height")]
        height: f64,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "question")]
        question: String,
        #[serde(rename = "variants", skip_serializing_if = "Option::is_none")]
        variants: Option<Vec<RichDetailPrototypeVariantsItem>>,
        #[serde(rename = "placeholders", skip_serializing_if = "Option::is_none")]
        placeholders: Option<String>,
        #[serde(rename = "wrote", skip_serializing_if = "Option::is_none")]
        wrote: Option<f64>,
        #[serde(rename = "styled", skip_serializing_if = "Option::is_none")]
        styled: Option<LiteralBool<true>>,
    },
    #[serde(rename = "replay")]
    Replay {
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "page")]
        page: f64,
    },
    #[serde(rename = "chart")]
    Chart {
        #[serde(rename = "chart")]
        chart: ChartSpec,
    },
    #[serde(rename = "table")]
    Table {
        #[serde(rename = "table")]
        table: TableSpec,
    },
    #[serde(rename = "plan")]
    Plan {
        #[serde(rename = "plan")]
        plan: PlanSpec,
    },
    #[serde(rename = "choice")]
    Choice {
        #[serde(rename = "choice")]
        choice: ChoiceSpec,
    },
    #[serde(rename = "round")]
    Round {
        #[serde(rename = "round")]
        round: RoundSpec,
    },
    #[serde(rename = "practice")]
    Practice {
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "topic")]
        topic: String,
        #[serde(rename = "concepts")]
        concepts: Vec<RichDetailPracticeConceptsItem>,
    },
    #[serde(rename = "practice-offer")]
    PracticeOffer {
        #[serde(rename = "topic")]
        topic: String,
        #[serde(rename = "concept")]
        concept: String,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "questions")]
        questions: f64,
    },
    #[serde(rename = "checklist")]
    Checklist {
        #[serde(rename = "checklist")]
        checklist: ChecklistSpec,
    },
    #[serde(rename = "visual-mode")]
    VisualMode {
        #[serde(rename = "mode")]
        mode: VisualModeSpec,
    },
    #[serde(rename = "image")]
    Image {
        #[serde(rename = "prompt")]
        prompt: String,
        #[serde(rename = "count")]
        count: f64,
    },
    #[serde(rename = "picture")]
    Picture {
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "caption")]
        caption: String,
    },
    #[serde(rename = "upload")]
    Upload {
        #[serde(rename = "prompt")]
        prompt: String,
        #[serde(rename = "accept")]
        accept: Vec<String>,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(RichDetail);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RichDetailPrototypeVariantsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "html")]
    pub html: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RichDetailPracticeConceptsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "kind")]
pub enum ToolDetail {
    #[serde(rename = "diff")]
    Diff {
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "add")]
        add: f64,
        #[serde(rename = "rm")]
        rm: f64,
        #[serde(rename = "lines")]
        lines: Vec<DiffLine>,
        #[serde(rename = "more")]
        more: f64,
        #[serde(rename = "created")]
        created: bool,
    },
    #[serde(rename = "visual")]
    Visual {
        #[serde(rename = "html")]
        html: String,
        #[serde(rename = "width")]
        width: f64,
        #[serde(rename = "height")]
        height: f64,
        #[serde(rename = "durationMs")]
        duration_ms: f64,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "interactive")]
        interactive: bool,
        #[serde(rename = "wrote", skip_serializing_if = "Option::is_none")]
        wrote: Option<f64>,
    },
    #[serde(rename = "prototype")]
    Prototype {
        #[serde(rename = "html")]
        html: String,
        #[serde(rename = "width")]
        width: f64,
        #[serde(rename = "height")]
        height: f64,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "question")]
        question: String,
        #[serde(rename = "variants", skip_serializing_if = "Option::is_none")]
        variants: Option<Vec<ToolDetailPrototypeVariantsItem>>,
        #[serde(rename = "placeholders", skip_serializing_if = "Option::is_none")]
        placeholders: Option<String>,
        #[serde(rename = "wrote", skip_serializing_if = "Option::is_none")]
        wrote: Option<f64>,
        #[serde(rename = "styled", skip_serializing_if = "Option::is_none")]
        styled: Option<LiteralBool<true>>,
    },
    #[serde(rename = "replay")]
    Replay {
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "page")]
        page: f64,
    },
    #[serde(rename = "chart")]
    Chart {
        #[serde(rename = "chart")]
        chart: ChartSpec,
    },
    #[serde(rename = "table")]
    Table {
        #[serde(rename = "table")]
        table: TableSpec,
    },
    #[serde(rename = "plan")]
    Plan {
        #[serde(rename = "plan")]
        plan: PlanSpec,
    },
    #[serde(rename = "choice")]
    Choice {
        #[serde(rename = "choice")]
        choice: ChoiceSpec,
    },
    #[serde(rename = "round")]
    Round {
        #[serde(rename = "round")]
        round: RoundSpec,
    },
    #[serde(rename = "practice")]
    Practice {
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "topic")]
        topic: String,
        #[serde(rename = "concepts")]
        concepts: Vec<ToolDetailPracticeConceptsItem>,
    },
    #[serde(rename = "practice-offer")]
    PracticeOffer {
        #[serde(rename = "topic")]
        topic: String,
        #[serde(rename = "concept")]
        concept: String,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "questions")]
        questions: f64,
    },
    #[serde(rename = "checklist")]
    Checklist {
        #[serde(rename = "checklist")]
        checklist: ChecklistSpec,
    },
    #[serde(rename = "visual-mode")]
    VisualMode {
        #[serde(rename = "mode")]
        mode: VisualModeSpec,
    },
    #[serde(rename = "image")]
    Image {
        #[serde(rename = "prompt")]
        prompt: String,
        #[serde(rename = "count")]
        count: f64,
    },
    #[serde(rename = "picture")]
    Picture {
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "caption")]
        caption: String,
    },
    #[serde(rename = "upload")]
    Upload {
        #[serde(rename = "prompt")]
        prompt: String,
        #[serde(rename = "accept")]
        accept: Vec<String>,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ToolDetail);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ToolDetailPrototypeVariantsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "html")]
    pub html: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ToolDetailPracticeConceptsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GenImage {
    #[serde(rename = "src")]
    pub src: String,
    #[serde(rename = "path")]
    pub path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AskedFile {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "bytes")]
    pub bytes: f64,
    #[serde(rename = "src", skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChangeFile {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "created")]
    pub created: bool,
    #[serde(rename = "note", skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChangeCard {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "turn")]
    pub turn: String,
    #[serde(rename = "owner")]
    pub owner: String,
    #[serde(rename = "main")]
    pub main: bool,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "files")]
    pub files: Vec<ChangeFile>,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "more")]
    pub more: f64,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<ChangeCardKind>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ChangeCardKind {
    #[serde(rename = "revert")]
    Revert,
    #[serde(rename = "shell")]
    Shell,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileDiff {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "created")]
    pub created: bool,
    #[serde(rename = "note", deserialize_with = "Option::deserialize")]
    pub note: Option<String>,
    #[serde(rename = "hunks")]
    pub hunks: Vec<FileDiffHunksItem>,
    #[serde(rename = "truncated")]
    pub truncated: bool,
    #[serde(rename = "lines", skip_serializing_if = "Option::is_none")]
    pub lines: Option<f64>,
    #[serde(rename = "revertable", skip_serializing_if = "Option::is_none")]
    pub revertable: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileDiffHunksItem {
    #[serde(rename = "a")]
    pub a: f64,
    #[serde(rename = "b")]
    pub b: f64,
    #[serde(rename = "lines")]
    pub lines: Vec<DiffLine>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChangeIndexFile {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "created", skip_serializing_if = "Option::is_none")]
    pub created: Option<bool>,
    #[serde(rename = "shell", skip_serializing_if = "Option::is_none")]
    pub shell: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum FileKind {
    #[serde(rename = "image")]
    Image,
    #[serde(rename = "pdf")]
    Pdf,
    #[serde(rename = "text")]
    Text,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Upload {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: FileKind,
    #[serde(rename = "mime")]
    pub mime: String,
    #[serde(rename = "data")]
    pub data: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Attachment {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "kind")]
    pub kind: FileKind,
    #[serde(rename = "thumb", skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    #[serde(rename = "src", skip_serializing_if = "Option::is_none")]
    pub src: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TextLink {
    #[serde(rename = "start")]
    pub start: f64,
    #[serde(rename = "end")]
    pub end: f64,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum OwnEvent {
    #[serde(rename = "user")]
    User {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "origin", skip_serializing_if = "Option::is_none")]
        origin: Option<SessionOrigin>,
        #[serde(rename = "pastes", skip_serializing_if = "Option::is_none")]
        pastes: Option<Vec<String>>,
        #[serde(rename = "files", skip_serializing_if = "Option::is_none")]
        files: Option<Vec<Attachment>>,
        #[serde(rename = "links", skip_serializing_if = "Option::is_none")]
        links: Option<Vec<TextLink>>,
        #[serde(rename = "queued", skip_serializing_if = "Option::is_none")]
        queued: Option<bool>,
        #[serde(rename = "stopped", skip_serializing_if = "Option::is_none")]
        stopped: Option<bool>,
        #[serde(rename = "phone", skip_serializing_if = "Option::is_none")]
        phone: Option<bool>,
    },
    #[serde(rename = "delivered")]
    Delivered {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "unqueued")]
    Unqueued {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "unsent", skip_serializing_if = "Option::is_none")]
        unsent: Option<LiteralBool<true>>,
        #[serde(rename = "retryable", skip_serializing_if = "Option::is_none")]
        retryable: Option<bool>,
    },
    #[serde(rename = "text")]
    Text {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "delta")]
        delta: String,
    },
    #[serde(rename = "thinking-delta")]
    ThinkingDelta {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "delta")]
        delta: String,
        #[serde(rename = "since")]
        since: f64,
    },
    #[serde(rename = "thinking")]
    Thinking {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "since", skip_serializing_if = "Option::is_none")]
        since: Option<f64>,
        #[serde(rename = "end", skip_serializing_if = "Option::is_none")]
        end: Option<f64>,
    },
    #[serde(rename = "tool")]
    Tool {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "verb")]
        verb: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "desc", skip_serializing_if = "Option::is_none")]
        desc: Option<String>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<ToolDetail>,
        #[serde(rename = "partial", skip_serializing_if = "Option::is_none")]
        partial: Option<bool>,
        #[serde(rename = "fold", skip_serializing_if = "Option::is_none")]
        fold: Option<String>,
        #[serde(rename = "replaces", skip_serializing_if = "Option::is_none")]
        replaces: Option<String>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    #[serde(rename = "tool-result")]
    ToolResult {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(
            rename = "choice",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        choice: Option<Option<f64>>,
        #[serde(rename = "answer", skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        #[serde(
            rename = "round",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        round: Option<Option<Vec<RoundPick>>>,
        #[serde(rename = "roundExtra", skip_serializing_if = "Option::is_none")]
        round_extra: Option<String>,
        #[serde(
            rename = "proto",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        proto: Option<Option<ProtoAnswer>>,
        #[serde(
            rename = "checklist",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        checklist: Option<Option<ChecklistAnswer>>,
        #[serde(rename = "png", skip_serializing_if = "Option::is_none")]
        png: Option<String>,
        #[serde(rename = "img", skip_serializing_if = "Option::is_none")]
        img: Option<String>,
        #[serde(
            rename = "visualMode",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        visual_mode: Option<Option<VisualModeAnswer>>,
        #[serde(rename = "images", skip_serializing_if = "Option::is_none")]
        images: Option<Vec<GenImage>>,
        #[serde(rename = "ms", skip_serializing_if = "Option::is_none")]
        ms: Option<f64>,
        #[serde(rename = "brief", skip_serializing_if = "Option::is_none")]
        brief: Option<String>,
        #[serde(rename = "video", skip_serializing_if = "Option::is_none")]
        video: Option<BrowserVideo>,
        #[serde(rename = "uploads", skip_serializing_if = "Option::is_none")]
        uploads: Option<Vec<AskedFile>>,
        #[serde(rename = "pagePngs", skip_serializing_if = "Option::is_none")]
        page_pngs: Option<Vec<ReplayPng>>,
        #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
        theme: Option<OwnEventToolResultTheme>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(rename = "practice", skip_serializing_if = "Option::is_none")]
        practice: Option<PracticeClosing>,
    },
    #[serde(rename = "permission")]
    Permission {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "tool")]
        tool: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(rename = "defaultToNo", skip_serializing_if = "Option::is_none")]
        default_to_no: Option<bool>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<DiffDetail>,
        #[serde(rename = "questions", skip_serializing_if = "Option::is_none")]
        questions: Option<Vec<Question>>,
        #[serde(rename = "plan", skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
        #[serde(rename = "back", skip_serializing_if = "Option::is_none")]
        back: Option<Mode>,
        #[serde(rename = "always", skip_serializing_if = "Option::is_none")]
        always: Option<LiteralBool<true>>,
    },
    #[serde(rename = "permission-resolved")]
    PermissionResolved {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "allow")]
        allow: bool,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<AskReply>,
        #[serde(rename = "elsewhere", skip_serializing_if = "Option::is_none")]
        elsewhere: Option<bool>,
        #[serde(rename = "cancelled", skip_serializing_if = "Option::is_none")]
        cancelled: Option<LiteralBool<true>>,
    },
    #[serde(rename = "turn-end")]
    TurnEnd {
        #[serde(rename = "ok")]
        ok: bool,
        #[serde(rename = "subtype")]
        subtype: String,
    },
    #[serde(rename = "status")]
    Status {
        #[serde(rename = "state")]
        state: Status,
    },
    #[serde(rename = "error")]
    Error {
        #[serde(rename = "message")]
        message: String,
    },
    #[serde(rename = "tldr")]
    Tldr {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "words")]
        words: f64,
    },
    #[serde(rename = "tool-note")]
    ToolNote {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "changes")]
    Changes {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "turn")]
        turn: String,
        #[serde(rename = "owner")]
        owner: String,
        #[serde(rename = "main")]
        main: bool,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "files")]
        files: Vec<ChangeFile>,
        #[serde(rename = "add")]
        add: f64,
        #[serde(rename = "rm")]
        rm: f64,
        #[serde(rename = "more")]
        more: f64,
        #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
        kind: Option<OwnEventChangesKind>,
    },
    #[serde(rename = "wake")]
    Wake {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: Vec<Wake>,
    },
    #[serde(rename = "quiet")]
    Quiet {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "hide", skip_serializing_if = "Option::is_none")]
        hide: Option<Vec<String>>,
    },
    #[serde(rename = "provider-switch")]
    ProviderSwitch {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: ProviderSide,
        #[serde(rename = "to")]
        to: ProviderSide,
    },
    #[serde(rename = "advisor")]
    Advisor {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "state")]
        state: AdvisorState,
        #[serde(rename = "since")]
        since: f64,
        #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
        usage: Option<AdvisorUsage>,
        #[serde(rename = "billing", skip_serializing_if = "Option::is_none")]
        billing: Option<AdvisorBilling>,
    },
    #[serde(rename = "cmdr-note")]
    CmdrNote {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "note")]
        note: CmdrNote,
    },
    #[serde(rename = "link-mark")]
    LinkMark {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "at")]
        at: f64,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(OwnEvent);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum OwnEventToolResultTheme {
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum OwnEventChangesKind {
    #[serde(rename = "revert")]
    Revert,
    #[serde(rename = "shell")]
    Shell,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RelayFrom {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum RelayedEvent {
    #[serde(rename = "text")]
    Text {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "delta")]
        delta: String,
    },
    #[serde(rename = "tool")]
    Tool {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "verb")]
        verb: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "desc", skip_serializing_if = "Option::is_none")]
        desc: Option<String>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<ToolDetail>,
        #[serde(rename = "partial", skip_serializing_if = "Option::is_none")]
        partial: Option<bool>,
        #[serde(rename = "fold", skip_serializing_if = "Option::is_none")]
        fold: Option<String>,
        #[serde(rename = "replaces", skip_serializing_if = "Option::is_none")]
        replaces: Option<String>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    #[serde(rename = "tool-result")]
    ToolResult {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(
            rename = "choice",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        choice: Option<Option<f64>>,
        #[serde(rename = "answer", skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        #[serde(
            rename = "round",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        round: Option<Option<Vec<RoundPick>>>,
        #[serde(rename = "roundExtra", skip_serializing_if = "Option::is_none")]
        round_extra: Option<String>,
        #[serde(
            rename = "proto",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        proto: Option<Option<ProtoAnswer>>,
        #[serde(
            rename = "checklist",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        checklist: Option<Option<ChecklistAnswer>>,
        #[serde(rename = "png", skip_serializing_if = "Option::is_none")]
        png: Option<String>,
        #[serde(rename = "img", skip_serializing_if = "Option::is_none")]
        img: Option<String>,
        #[serde(
            rename = "visualMode",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        visual_mode: Option<Option<VisualModeAnswer>>,
        #[serde(rename = "images", skip_serializing_if = "Option::is_none")]
        images: Option<Vec<GenImage>>,
        #[serde(rename = "ms", skip_serializing_if = "Option::is_none")]
        ms: Option<f64>,
        #[serde(rename = "brief", skip_serializing_if = "Option::is_none")]
        brief: Option<String>,
        #[serde(rename = "video", skip_serializing_if = "Option::is_none")]
        video: Option<BrowserVideo>,
        #[serde(rename = "uploads", skip_serializing_if = "Option::is_none")]
        uploads: Option<Vec<AskedFile>>,
        #[serde(rename = "pagePngs", skip_serializing_if = "Option::is_none")]
        page_pngs: Option<Vec<ReplayPng>>,
        #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
        theme: Option<RelayedEventToolResultTheme>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(rename = "practice", skip_serializing_if = "Option::is_none")]
        practice: Option<PracticeClosing>,
    },
    #[serde(rename = "permission")]
    Permission {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "tool")]
        tool: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(rename = "defaultToNo", skip_serializing_if = "Option::is_none")]
        default_to_no: Option<bool>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<DiffDetail>,
        #[serde(rename = "questions", skip_serializing_if = "Option::is_none")]
        questions: Option<Vec<Question>>,
        #[serde(rename = "plan", skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
        #[serde(rename = "back", skip_serializing_if = "Option::is_none")]
        back: Option<Mode>,
        #[serde(rename = "always", skip_serializing_if = "Option::is_none")]
        always: Option<LiteralBool<true>>,
    },
    #[serde(rename = "permission-resolved")]
    PermissionResolved {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "allow")]
        allow: bool,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<AskReply>,
        #[serde(rename = "elsewhere", skip_serializing_if = "Option::is_none")]
        elsewhere: Option<bool>,
        #[serde(rename = "cancelled", skip_serializing_if = "Option::is_none")]
        cancelled: Option<LiteralBool<true>>,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(RelayedEvent);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RelayedEventToolResultTheme {
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum RelayEvent {
    #[serde(rename = "cmdr-relay")]
    CmdrRelay {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: RelayFrom,
        #[serde(rename = "event")]
        event: RelayedEvent,
    },
    #[serde(rename = "cmdr-relay-end")]
    CmdrRelayEnd {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(RelayEvent);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum ServerEvent {
    #[serde(rename = "user")]
    User {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "origin", skip_serializing_if = "Option::is_none")]
        origin: Option<SessionOrigin>,
        #[serde(rename = "pastes", skip_serializing_if = "Option::is_none")]
        pastes: Option<Vec<String>>,
        #[serde(rename = "files", skip_serializing_if = "Option::is_none")]
        files: Option<Vec<Attachment>>,
        #[serde(rename = "links", skip_serializing_if = "Option::is_none")]
        links: Option<Vec<TextLink>>,
        #[serde(rename = "queued", skip_serializing_if = "Option::is_none")]
        queued: Option<bool>,
        #[serde(rename = "stopped", skip_serializing_if = "Option::is_none")]
        stopped: Option<bool>,
        #[serde(rename = "phone", skip_serializing_if = "Option::is_none")]
        phone: Option<bool>,
    },
    #[serde(rename = "delivered")]
    Delivered {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "unqueued")]
    Unqueued {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "unsent", skip_serializing_if = "Option::is_none")]
        unsent: Option<LiteralBool<true>>,
        #[serde(rename = "retryable", skip_serializing_if = "Option::is_none")]
        retryable: Option<bool>,
    },
    #[serde(rename = "text")]
    Text {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "delta")]
        delta: String,
    },
    #[serde(rename = "thinking-delta")]
    ThinkingDelta {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "delta")]
        delta: String,
        #[serde(rename = "since")]
        since: f64,
    },
    #[serde(rename = "thinking")]
    Thinking {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "since", skip_serializing_if = "Option::is_none")]
        since: Option<f64>,
        #[serde(rename = "end", skip_serializing_if = "Option::is_none")]
        end: Option<f64>,
    },
    #[serde(rename = "tool")]
    Tool {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "verb")]
        verb: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "desc", skip_serializing_if = "Option::is_none")]
        desc: Option<String>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<ToolDetail>,
        #[serde(rename = "partial", skip_serializing_if = "Option::is_none")]
        partial: Option<bool>,
        #[serde(rename = "fold", skip_serializing_if = "Option::is_none")]
        fold: Option<String>,
        #[serde(rename = "replaces", skip_serializing_if = "Option::is_none")]
        replaces: Option<String>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    #[serde(rename = "tool-result")]
    ToolResult {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(
            rename = "choice",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        choice: Option<Option<f64>>,
        #[serde(rename = "answer", skip_serializing_if = "Option::is_none")]
        answer: Option<String>,
        #[serde(
            rename = "round",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        round: Option<Option<Vec<RoundPick>>>,
        #[serde(rename = "roundExtra", skip_serializing_if = "Option::is_none")]
        round_extra: Option<String>,
        #[serde(
            rename = "proto",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        proto: Option<Option<ProtoAnswer>>,
        #[serde(
            rename = "checklist",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        checklist: Option<Option<ChecklistAnswer>>,
        #[serde(rename = "png", skip_serializing_if = "Option::is_none")]
        png: Option<String>,
        #[serde(rename = "img", skip_serializing_if = "Option::is_none")]
        img: Option<String>,
        #[serde(
            rename = "visualMode",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        visual_mode: Option<Option<VisualModeAnswer>>,
        #[serde(rename = "images", skip_serializing_if = "Option::is_none")]
        images: Option<Vec<GenImage>>,
        #[serde(rename = "ms", skip_serializing_if = "Option::is_none")]
        ms: Option<f64>,
        #[serde(rename = "brief", skip_serializing_if = "Option::is_none")]
        brief: Option<String>,
        #[serde(rename = "video", skip_serializing_if = "Option::is_none")]
        video: Option<BrowserVideo>,
        #[serde(rename = "uploads", skip_serializing_if = "Option::is_none")]
        uploads: Option<Vec<AskedFile>>,
        #[serde(rename = "pagePngs", skip_serializing_if = "Option::is_none")]
        page_pngs: Option<Vec<ReplayPng>>,
        #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
        theme: Option<ServerEventToolResultTheme>,
        #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
        #[serde(rename = "practice", skip_serializing_if = "Option::is_none")]
        practice: Option<PracticeClosing>,
    },
    #[serde(rename = "permission")]
    Permission {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "tool")]
        tool: String,
        #[serde(rename = "summary")]
        summary: String,
        #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        #[serde(rename = "defaultToNo", skip_serializing_if = "Option::is_none")]
        default_to_no: Option<bool>,
        #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
        detail: Option<DiffDetail>,
        #[serde(rename = "questions", skip_serializing_if = "Option::is_none")]
        questions: Option<Vec<Question>>,
        #[serde(rename = "plan", skip_serializing_if = "Option::is_none")]
        plan: Option<String>,
        #[serde(rename = "back", skip_serializing_if = "Option::is_none")]
        back: Option<Mode>,
        #[serde(rename = "always", skip_serializing_if = "Option::is_none")]
        always: Option<LiteralBool<true>>,
    },
    #[serde(rename = "permission-resolved")]
    PermissionResolved {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "allow")]
        allow: bool,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<AskReply>,
        #[serde(rename = "elsewhere", skip_serializing_if = "Option::is_none")]
        elsewhere: Option<bool>,
        #[serde(rename = "cancelled", skip_serializing_if = "Option::is_none")]
        cancelled: Option<LiteralBool<true>>,
    },
    #[serde(rename = "turn-end")]
    TurnEnd {
        #[serde(rename = "ok")]
        ok: bool,
        #[serde(rename = "subtype")]
        subtype: String,
    },
    #[serde(rename = "status")]
    Status {
        #[serde(rename = "state")]
        state: Status,
    },
    #[serde(rename = "error")]
    Error {
        #[serde(rename = "message")]
        message: String,
    },
    #[serde(rename = "tldr")]
    Tldr {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "words")]
        words: f64,
    },
    #[serde(rename = "tool-note")]
    ToolNote {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "changes")]
    Changes {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "turn")]
        turn: String,
        #[serde(rename = "owner")]
        owner: String,
        #[serde(rename = "main")]
        main: bool,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "files")]
        files: Vec<ChangeFile>,
        #[serde(rename = "add")]
        add: f64,
        #[serde(rename = "rm")]
        rm: f64,
        #[serde(rename = "more")]
        more: f64,
        #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
        kind: Option<ServerEventChangesKind>,
    },
    #[serde(rename = "wake")]
    Wake {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: Vec<Wake>,
    },
    #[serde(rename = "quiet")]
    Quiet {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "hide", skip_serializing_if = "Option::is_none")]
        hide: Option<Vec<String>>,
    },
    #[serde(rename = "provider-switch")]
    ProviderSwitch {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: ProviderSide,
        #[serde(rename = "to")]
        to: ProviderSide,
    },
    #[serde(rename = "advisor")]
    Advisor {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "state")]
        state: AdvisorState,
        #[serde(rename = "since")]
        since: f64,
        #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
        usage: Option<AdvisorUsage>,
        #[serde(rename = "billing", skip_serializing_if = "Option::is_none")]
        billing: Option<AdvisorBilling>,
    },
    #[serde(rename = "cmdr-note")]
    CmdrNote {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "note")]
        note: CmdrNote,
    },
    #[serde(rename = "link-mark")]
    LinkMark {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "cmdr-relay")]
    CmdrRelay {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "from")]
        from: RelayFrom,
        #[serde(rename = "event")]
        event: RelayedEvent,
    },
    #[serde(rename = "cmdr-relay-end")]
    CmdrRelayEnd {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ServerEvent);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerEventToolResultTheme {
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerEventChangesKind {
    #[serde(rename = "revert")]
    Revert,
    #[serde(rename = "shell")]
    Shell,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CmdrRef {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CmdrAnswerBy {
    #[serde(rename = "you")]
    You,
    #[serde(rename = "phone")]
    Phone,
    #[serde(rename = "cancelled")]
    Cancelled,
    #[serde(rename = "commander")]
    Commander,
    #[serde(untagged)]
    Unknown(String),
}

pub type CmdrSide = ProviderSide;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "kind")]
pub enum CmdrNote {
    #[serde(rename = "ask")]
    Ask {
        #[serde(rename = "refs")]
        refs: Vec<CmdrRef>,
    },
    #[serde(rename = "failed")]
    Failed {
        #[serde(rename = "refs")]
        refs: Vec<CmdrRef>,
    },
    #[serde(rename = "done")]
    Done {
        #[serde(rename = "refs")]
        refs: Vec<CmdrRef>,
    },
    #[serde(rename = "handoff")]
    Handoff {
        #[serde(rename = "from")]
        from: CmdrSide,
        #[serde(rename = "to")]
        to: CmdrSide,
    },
    #[serde(rename = "answered")]
    Answered {
        #[serde(rename = "ref")]
        r#ref: CmdrRef,
        #[serde(rename = "allow", deserialize_with = "Option::deserialize")]
        allow: Option<bool>,
        #[serde(rename = "by")]
        by: CmdrAnswerBy,
        #[serde(rename = "tool")]
        tool: String,
        #[serde(rename = "command")]
        command: String,
        #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(CmdrNote);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Wake {
    #[serde(rename = "via", deserialize_with = "Option::deserialize")]
    pub via: Option<WakeVia>,
    #[serde(rename = "name")]
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum WakeVia {
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "command")]
    Command,
    #[serde(rename = "monitor")]
    Monitor,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProviderSide {
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "model")]
    pub model: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FindHit {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "seq")]
    pub seq: i64,
    #[serde(rename = "n")]
    pub n: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum WatchKind {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "plan")]
    Plan,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "permission")]
    Permission,
    #[serde(rename = "error")]
    Error,
    #[serde(rename = "turn-end")]
    TurnEnd,
    #[serde(rename = "note")]
    Note,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WatchEntry {
    #[serde(rename = "k")]
    pub k: WatchKind,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "at", deserialize_with = "Option::deserialize")]
    pub at: Option<f64>,
    #[serde(rename = "end", skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
    #[serde(rename = "verb", skip_serializing_if = "Option::is_none")]
    pub verb: Option<String>,
    #[serde(rename = "s", skip_serializing_if = "Option::is_none")]
    pub s: Option<String>,
    #[serde(rename = "desc", skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    #[serde(rename = "why", skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(rename = "add", skip_serializing_if = "Option::is_none")]
    pub add: Option<f64>,
    #[serde(rename = "rm", skip_serializing_if = "Option::is_none")]
    pub rm: Option<f64>,
    #[serde(rename = "created", skip_serializing_if = "Option::is_none")]
    pub created: Option<LiteralBool<true>>,
    #[serde(rename = "err", skip_serializing_if = "Option::is_none")]
    pub err: Option<LiteralBool<true>>,
    #[serde(rename = "plan", skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanSpec>,
    #[serde(rename = "state", skip_serializing_if = "Option::is_none")]
    pub state: Option<AgentState>,
    #[serde(rename = "goal", skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    #[serde(rename = "d", skip_serializing_if = "Option::is_none")]
    pub d: Option<f64>,
    #[serde(rename = "n", skip_serializing_if = "Option::is_none")]
    pub n: Option<f64>,
    #[serde(rename = "out", skip_serializing_if = "Option::is_none")]
    pub out: Option<String>,
    #[serde(rename = "exit", skip_serializing_if = "Option::is_none")]
    pub exit: Option<f64>,
    #[serde(rename = "t", skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    #[serde(rename = "cut", skip_serializing_if = "Option::is_none")]
    pub cut: Option<LiteralBool<true>>,
    #[serde(rename = "mid", skip_serializing_if = "Option::is_none")]
    pub mid: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WatchSub {
    #[serde(rename = "aid")]
    pub aid: String,
    #[serde(rename = "rev")]
    pub rev: f64,
    #[serde(rename = "more")]
    pub more: f64,
    #[serde(rename = "entries")]
    pub entries: Vec<WatchEntry>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WatchPage {
    #[serde(rename = "entries")]
    pub entries: Vec<WatchEntry>,
    #[serde(rename = "page", deserialize_with = "Option::deserialize")]
    pub page: Option<f64>,
    #[serde(rename = "before", deserialize_with = "Option::deserialize")]
    pub before: Option<i64>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "subs", skip_serializing_if = "Option::is_none")]
    pub subs: Option<Vec<WatchSub>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CheckKind {
    #[serde(rename = "types")]
    Types,
    #[serde(rename = "tests")]
    Tests,
    #[serde(rename = "build")]
    Build,
    #[serde(rename = "lint")]
    Lint,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AgentState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileTouch {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "mode")]
    pub mode: FileTouchMode,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum FileTouchMode {
    #[serde(rename = "edited")]
    Edited,
    #[serde(rename = "read")]
    Read,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Steps {
    #[serde(rename = "total")]
    pub total: f64,
    #[serde(rename = "done")]
    pub done: f64,
    #[serde(rename = "avgMs", deserialize_with = "Option::deserialize")]
    pub avg_ms: Option<f64>,
    #[serde(rename = "lastAt")]
    pub last_at: f64,
    #[serde(rename = "task")]
    pub task: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentRow {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "taskId", deserialize_with = "Option::deserialize")]
    pub task_id: Option<String>,
    #[serde(rename = "main")]
    pub main: bool,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "spoken", skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "effort", deserialize_with = "Option::deserialize")]
    pub effort: Option<String>,
    #[serde(rename = "serviceTier", skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<AgentRowServiceTier>,
    #[serde(rename = "state")]
    pub state: AgentState,
    #[serde(rename = "startedAt")]
    pub started_at: f64,
    #[serde(rename = "endedAt", deserialize_with = "Option::deserialize")]
    pub ended_at: Option<f64>,
    #[serde(rename = "tokens", deserialize_with = "Option::deserialize")]
    pub tokens: Option<f64>,
    #[serde(rename = "window", deserialize_with = "Option::deserialize")]
    pub window: Option<f64>,
    #[serde(rename = "used", skip_serializing_if = "Option::is_none")]
    pub used: Option<f64>,
    #[serde(rename = "durationMs", skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<f64>,
    #[serde(rename = "steps", deserialize_with = "Option::deserialize")]
    pub steps: Option<Steps>,
    #[serde(rename = "stepLog")]
    pub step_log: Vec<String>,
    #[serde(rename = "now")]
    pub now: String,
    #[serde(rename = "summary", skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(rename = "files")]
    pub files: Vec<FileTouch>,
    #[serde(rename = "filesMore", skip_serializing_if = "Option::is_none")]
    pub files_more: Option<f64>,
    #[serde(rename = "said")]
    pub said: String,
    #[serde(rename = "rev")]
    pub rev: f64,
    #[serde(rename = "followUpCount")]
    pub follow_up_count: f64,
    #[serde(rename = "lastFollowUp", deserialize_with = "Option::deserialize")]
    pub last_follow_up: Option<String>,
    #[serde(rename = "canStop")]
    pub can_stop: bool,
    #[serde(rename = "kind")]
    pub kind: AgentRowKind,
    #[serde(rename = "canMessage")]
    pub can_message: bool,
    #[serde(rename = "relay", skip_serializing_if = "Option::is_none")]
    pub relay: Option<LiteralBool<true>>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "lastAt", skip_serializing_if = "Option::is_none")]
    pub last_at: Option<f64>,
    #[serde(rename = "toolUses", skip_serializing_if = "Option::is_none")]
    pub tool_uses: Option<f64>,
    #[serde(rename = "shell", skip_serializing_if = "Option::is_none")]
    pub shell: Option<LiteralBool<true>>,
    #[serde(rename = "agents", skip_serializing_if = "Option::is_none")]
    pub agents: Option<f64>,
    #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(rename = "phase", skip_serializing_if = "Option::is_none")]
    pub phase: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AgentRowServiceTier {
    #[serde(rename = "priority")]
    Priority,
    #[serde(rename = "ultrafast")]
    Ultrafast,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AgentRowKind {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    Opencode,
    #[serde(rename = "workflow")]
    Workflow,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ProcState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProcRow {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "label", deserialize_with = "Option::deserialize")]
    pub label: Option<String>,
    #[serde(rename = "state")]
    pub state: ProcState,
    #[serde(rename = "startedAt")]
    pub started_at: f64,
    #[serde(rename = "endedAt", deserialize_with = "Option::deserialize")]
    pub ended_at: Option<f64>,
    #[serde(rename = "summary", deserialize_with = "Option::deserialize")]
    pub summary: Option<String>,
    #[serde(rename = "exit", deserialize_with = "Option::deserialize")]
    pub exit: Option<f64>,
    #[serde(rename = "tool", skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(rename = "ms", skip_serializing_if = "Option::is_none")]
    pub ms: Option<f64>,
    #[serde(rename = "owner", skip_serializing_if = "Option::is_none")]
    pub owner: Option<ProcRowOwner>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProcRowOwner {
    #[serde(rename = "kind")]
    pub kind: ProcRowOwnerKind,
    #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "label")]
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ProcRowOwnerKind {
    #[serde(rename = "main")]
    Main,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    Opencode,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Panel {
    #[serde(rename = "active")]
    pub active: bool,
    #[serde(rename = "agents")]
    pub agents: Vec<AgentRow>,
    #[serde(rename = "procs")]
    pub procs: Vec<ProcRow>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PanelPatch {
    #[serde(rename = "active")]
    pub active: bool,
    #[serde(rename = "full")]
    pub full: bool,
    #[serde(rename = "agents")]
    pub agents: Vec<AgentRow>,
    #[serde(rename = "procs")]
    pub procs: Vec<ProcRow>,
    #[serde(rename = "agentOrder", skip_serializing_if = "Option::is_none")]
    pub agent_order: Option<Vec<String>>,
    #[serde(rename = "procOrder", skip_serializing_if = "Option::is_none")]
    pub proc_order: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentLive {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "cut", skip_serializing_if = "Option::is_none")]
    pub cut: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentText {
    #[serde(rename = "rev")]
    pub rev: f64,
    #[serde(rename = "task")]
    pub task: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "result", deserialize_with = "Option::deserialize")]
    pub result: Option<String>,
    #[serde(rename = "followUps")]
    pub follow_ups: Vec<AgentTextFollowUpsItem>,
    #[serde(
        rename = "live",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub live: Option<Option<AgentLive>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentTextFollowUpsItem {
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "text")]
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LogSource {
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "file")]
    File,
    #[serde(rename = "redirect")]
    Redirect,
    #[serde(rename = "summary")]
    Summary,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LogSourceInfo {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "kind")]
    pub kind: LogSource,
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "bytes")]
    pub bytes: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChapterFile {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "add")]
    pub add: f64,
    #[serde(rename = "rm")]
    pub rm: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Chapter {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "startedAt", deserialize_with = "Option::deserialize")]
    pub started_at: Option<f64>,
    #[serde(rename = "endedAt", deserialize_with = "Option::deserialize")]
    pub ended_at: Option<f64>,
    #[serde(rename = "files")]
    pub files: Vec<ChapterFile>,
    #[serde(rename = "tools")]
    pub tools: f64,
    #[serde(rename = "reads")]
    pub reads: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HeadsUpAction {
    #[serde(rename = "kind")]
    pub kind: HeadsUpActionKind,
    #[serde(rename = "target")]
    pub target: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum HeadsUpActionKind {
    #[serde(rename = "review")]
    Review,
    #[serde(rename = "log")]
    Log,
    #[serde(rename = "switch")]
    Switch,
    #[serde(rename = "force-stop")]
    ForceStop,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "model")]
    Model,
    #[serde(rename = "challenge")]
    Challenge,
    #[serde(rename = "link")]
    Link,
    #[serde(rename = "link-copy")]
    LinkCopy,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PeerAsk {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "tool")]
    pub tool: String,
    #[serde(rename = "summary")]
    pub summary: String,
    #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
    pub detail: Option<DiffDetail>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaimChecker {
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "model")]
    pub model: String,
}

pub type ClaimAgent = String;

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaimVerdict {
    #[serde(rename = "claim")]
    pub claim: f64,
    #[serde(rename = "verdict")]
    pub verdict: ClaimVerdictVerdict,
    #[serde(rename = "note")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClaimVerdictVerdict {
    #[serde(rename = "confirmed")]
    Confirmed,
    #[serde(rename = "partial")]
    Partial,
    #[serde(rename = "wrong")]
    Wrong,
    #[serde(rename = "external")]
    External,
    #[serde(rename = "unclear")]
    Unclear,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaimClosingVerdict {
    #[serde(rename = "claim")]
    pub claim: f64,
    #[serde(rename = "verdict")]
    pub verdict: ClaimClosingVerdictVerdict,
    #[serde(rename = "note")]
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClaimClosingVerdictVerdict {
    #[serde(rename = "resolved")]
    Resolved,
    #[serde(rename = "open")]
    Open,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaimCheck<V = ClaimVerdict> {
    #[serde(rename = "agent")]
    pub agent: ClaimAgent,
    #[serde(rename = "status")]
    pub status: ClaimCheckStatus,
    #[serde(rename = "verdicts")]
    pub verdicts: Vec<V>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClaimCheckStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ClaimClosing {
    #[serde(rename = "items")]
    pub items: Vec<String>,
    #[serde(rename = "checks")]
    pub checks: Vec<ClaimCheck<ClaimClosingVerdict>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HeadsUp {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "need")]
    pub need: bool,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "detail")]
    pub detail: String,
    #[serde(rename = "action", deserialize_with = "Option::deserialize")]
    pub action: Option<HeadsUpAction>,
    #[serde(rename = "dismissable")]
    pub dismissable: bool,
    #[serde(rename = "ask", skip_serializing_if = "Option::is_none")]
    pub ask: Option<PeerAsk>,
    #[serde(rename = "claims", skip_serializing_if = "Option::is_none")]
    pub claims: Option<Vec<String>>,
    #[serde(rename = "claimWhy", skip_serializing_if = "Option::is_none")]
    pub claim_why: Option<Vec<String>>,
    #[serde(rename = "checks", skip_serializing_if = "Option::is_none")]
    pub checks: Option<Vec<ClaimCheck>>,
    #[serde(rename = "codexReady", skip_serializing_if = "Option::is_none")]
    pub codex_ready: Option<bool>,
    #[serde(rename = "final", skip_serializing_if = "Option::is_none")]
    pub r#final: Option<bool>,
    #[serde(rename = "closing", skip_serializing_if = "Option::is_none")]
    pub closing: Option<ClaimClosing>,
    #[serde(rename = "claimCheckers", skip_serializing_if = "Option::is_none")]
    pub claim_checkers: Option<Vec<ClaimChecker>>,
    #[serde(rename = "claimExtracting", skip_serializing_if = "Option::is_none")]
    pub claim_extracting: Option<bool>,
    #[serde(rename = "claimReplyId", skip_serializing_if = "Option::is_none")]
    pub claim_reply_id: Option<String>,
    #[serde(rename = "linkDraft", skip_serializing_if = "Option::is_none")]
    pub link_draft: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ContextDetail {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "tokens")]
    pub tokens: f64,
    #[serde(rename = "children", skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<ContextDetail>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ContextCategory {
    #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "tokens")]
    pub tokens: f64,
    #[serde(rename = "kind")]
    pub kind: ContextCategoryKind,
    #[serde(rename = "more", skip_serializing_if = "Option::is_none")]
    pub more: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ContextCategoryKind {
    #[serde(rename = "used")]
    Used,
    #[serde(rename = "free")]
    Free,
    #[serde(rename = "buffer")]
    Buffer,
    #[serde(rename = "deferred")]
    Deferred,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ContextBreakdown {
    Case1 {
        #[serde(rename = "provider")]
        provider: ContextBreakdownCase1Provider,
        #[serde(rename = "categories")]
        categories: Vec<ContextCategory>,
        #[serde(rename = "at")]
        at: f64,
    },
    Case2 {
        #[serde(rename = "provider")]
        provider: ContextBreakdownCase2Provider,
        #[serde(rename = "input")]
        input: f64,
        #[serde(rename = "cachedInput")]
        cached_input: f64,
        #[serde(rename = "cacheWriteInput", skip_serializing_if = "Option::is_none")]
        cache_write_input: Option<f64>,
        #[serde(rename = "output")]
        output: f64,
        #[serde(rename = "reasoning")]
        reasoning: f64,
    },
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ContextBreakdownCase1Provider {
    #[serde(rename = "claude")]
    Claude,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ContextBreakdownCase2Provider {
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "opencode")]
    Opencode,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ContextUsage {
    #[serde(rename = "pct")]
    pub pct: f64,
    #[serde(rename = "used")]
    pub used: f64,
    #[serde(rename = "max")]
    pub max: f64,
    #[serde(rename = "compactAt", deserialize_with = "Option::deserialize")]
    pub compact_at: Option<f64>,
    #[serde(rename = "handoffAt", deserialize_with = "Option::deserialize")]
    pub handoff_at: Option<f64>,
    #[serde(rename = "breakdown", skip_serializing_if = "Option::is_none")]
    pub breakdown: Option<ContextBreakdown>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AdvisorTotals {
    #[serde(rename = "calls")]
    pub calls: f64,
    #[serde(rename = "tokens")]
    pub tokens: f64,
    #[serde(rename = "cost")]
    pub cost: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionUsage {
    #[serde(rename = "ctx", deserialize_with = "Option::deserialize")]
    pub ctx: Option<ContextUsage>,
    #[serde(rename = "cost", deserialize_with = "Option::deserialize")]
    pub cost: Option<f64>,
    #[serde(rename = "tokens", deserialize_with = "Option::deserialize")]
    pub tokens: Option<f64>,
    #[serde(rename = "compacting")]
    pub compacting: bool,
    #[serde(rename = "advisor", skip_serializing_if = "Option::is_none")]
    pub advisor: Option<AdvisorTotals>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum HandoffPhase {
    #[serde(rename = "writing")]
    Writing,
    #[serde(rename = "compacting")]
    Compacting,
    #[serde(rename = "handing")]
    Handing,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HandoffState {
    #[serde(rename = "phase")]
    pub phase: HandoffPhase,
    #[serde(rename = "steps")]
    pub steps: BTreeMap<HandoffPhase, f64>,
    #[serde(rename = "startedAt")]
    pub started_at: f64,
    #[serde(rename = "endedAt", deserialize_with = "Option::deserialize")]
    pub ended_at: Option<f64>,
    #[serde(rename = "pre", deserialize_with = "Option::deserialize")]
    pub pre: Option<f64>,
    #[serde(rename = "post", deserialize_with = "Option::deserialize")]
    pub post: Option<f64>,
    #[serde(rename = "path", deserialize_with = "Option::deserialize")]
    pub path: Option<String>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "held")]
    pub held: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Toast {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "until")]
    pub until: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UiPress {
    #[serde(rename = "plugin")]
    pub plugin: String,
    #[serde(rename = "handle")]
    pub handle: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UiElement {
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(rename = "props", skip_serializing_if = "Option::is_none")]
    pub props: Option<BTreeMap<String, Value>>,
    #[serde(rename = "children", skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<UiNode>>,
    #[serde(rename = "press", skip_serializing_if = "Option::is_none")]
    pub press: Option<UiPress>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum UiNode {
    Text(String),
    Element(UiElement),
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum UiPromptOp {
    #[serde(rename = "read")]
    Read,
    #[serde(rename = "fill")]
    Fill,
    #[serde(rename = "suggest")]
    Suggest,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UiPromptAnswer {
    #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "cursor", skip_serializing_if = "Option::is_none")]
    pub cursor: Option<f64>,
    #[serde(rename = "filled", skip_serializing_if = "Option::is_none")]
    pub filled: Option<bool>,
    #[serde(rename = "shown", skip_serializing_if = "Option::is_none")]
    pub shown: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActiveSkill {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "how")]
    pub how: ActiveSkillHow,
    #[serde(rename = "desc", skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "kept", skip_serializing_if = "Option::is_none")]
    pub kept: Option<LiteralBool<true>>,
    #[serde(rename = "lost", skip_serializing_if = "Option::is_none")]
    pub lost: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ActiveSkillHow {
    #[serde(rename = "tool")]
    Tool,
    #[serde(rename = "slash")]
    Slash,
    #[serde(rename = "chip")]
    Chip,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionMap {
    #[serde(rename = "cutTurn", skip_serializing_if = "Option::is_none")]
    pub cut_turn: Option<SessionMapCutTurn>,
    #[serde(rename = "chapters")]
    pub chapters: Vec<Chapter>,
    #[serde(rename = "now")]
    pub now: String,
    #[serde(rename = "need")]
    pub need: bool,
    #[serde(rename = "headsUps")]
    pub heads_ups: Vec<HeadsUp>,
    #[serde(rename = "usage")]
    pub usage: SessionUsage,
    #[serde(rename = "handoff", deserialize_with = "Option::deserialize")]
    pub handoff: Option<HandoffState>,
    #[serde(rename = "toasts")]
    pub toasts: Vec<Toast>,
    #[serde(rename = "above", deserialize_with = "Option::deserialize")]
    pub above: Option<UiNode>,
    #[serde(rename = "skills")]
    pub skills: Vec<ActiveSkill>,
    #[serde(rename = "cmdr", skip_serializing_if = "Option::is_none")]
    pub cmdr: Option<CommanderRows>,
    #[serde(rename = "cmdrAuto", skip_serializing_if = "Option::is_none")]
    pub cmdr_auto: Option<bool>,
    #[serde(rename = "groupAsks", skip_serializing_if = "Option::is_none")]
    pub group_asks: Option<Vec<PinnedAsk>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionMapCutTurn {
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "pending")]
    pub pending: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MapPatch {
    #[serde(rename = "cutTurn", skip_serializing_if = "Option::is_none")]
    pub cut_turn: Option<MapPatchCutTurn>,
    #[serde(rename = "chapters")]
    pub chapters: Vec<Chapter>,
    #[serde(rename = "now")]
    pub now: String,
    #[serde(rename = "need")]
    pub need: bool,
    #[serde(rename = "headsUps")]
    pub heads_ups: Vec<HeadsUp>,
    #[serde(rename = "usage")]
    pub usage: SessionUsage,
    #[serde(rename = "handoff", deserialize_with = "Option::deserialize")]
    pub handoff: Option<HandoffState>,
    #[serde(rename = "toasts")]
    pub toasts: Vec<Toast>,
    #[serde(rename = "above", deserialize_with = "Option::deserialize")]
    pub above: Option<UiNode>,
    #[serde(rename = "skills")]
    pub skills: Vec<ActiveSkill>,
    #[serde(rename = "cmdr", skip_serializing_if = "Option::is_none")]
    pub cmdr: Option<CommanderRows>,
    #[serde(rename = "cmdrAuto", skip_serializing_if = "Option::is_none")]
    pub cmdr_auto: Option<bool>,
    #[serde(rename = "groupAsks", skip_serializing_if = "Option::is_none")]
    pub group_asks: Option<Vec<PinnedAsk>>,
    #[serde(rename = "full")]
    pub full: bool,
    #[serde(rename = "chapterOrder", skip_serializing_if = "Option::is_none")]
    pub chapter_order: Option<Vec<String>>,
    #[serde(rename = "cmdrOrder", skip_serializing_if = "Option::is_none")]
    pub cmdr_order: Option<MapPatchCmdrOrder>,
    #[serde(rename = "groupAskOrder", skip_serializing_if = "Option::is_none")]
    pub group_ask_order: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MapPatchCutTurn {
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "pending")]
    pub pending: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MapPatchCmdrOrder {
    #[serde(rename = "asks", skip_serializing_if = "Option::is_none")]
    pub asks: Option<Vec<String>>,
    #[serde(rename = "agents", skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PinnedAsk {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "ask")]
    pub ask: PeerAsk,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "auto", skip_serializing_if = "Option::is_none")]
    pub auto: Option<PinnedAskAuto>,
    #[serde(rename = "why", skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum PinnedAskAuto {
    #[serde(rename = "queued")]
    Queued,
    #[serde(rename = "reviewing")]
    Reviewing,
    #[serde(rename = "held")]
    Held,
    #[serde(rename = "left")]
    Left,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CmdrTasks {
    #[serde(rename = "done")]
    pub done: f64,
    #[serde(rename = "total")]
    pub total: f64,
    #[serde(rename = "steps")]
    pub steps: Vec<CmdrTasksStepsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CmdrTasksStepsItem {
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "status")]
    pub status: StepStatus,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CmdrAgents {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "agents")]
    pub agents: Vec<CmdrAgentsAgentsItem>,
    #[serde(rename = "more")]
    pub more: f64,
    #[serde(rename = "live")]
    pub live: f64,
    #[serde(rename = "tasks", skip_serializing_if = "Option::is_none")]
    pub tasks: Option<CmdrTasks>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CmdrAgentsAgentsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "state")]
    pub state: AgentState,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CommanderRows {
    #[serde(rename = "asks")]
    pub asks: Vec<PinnedAsk>,
    #[serde(rename = "agents")]
    pub agents: Vec<CmdrAgents>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CommanderLogEntry {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "by")]
    pub by: CommanderLogEntryBy,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(rename = "sessionName", skip_serializing_if = "Option::is_none")]
    pub session_name: Option<String>,
    #[serde(rename = "open")]
    pub open: bool,
    #[serde(rename = "closedAt", skip_serializing_if = "Option::is_none")]
    pub closed_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CommanderLogEntryBy {
    #[serde(rename = "commander")]
    Commander,
    #[serde(rename = "app")]
    App,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum LimitKey {
    #[serde(rename = "five_hour")]
    FiveHour,
    #[serde(rename = "seven_day")]
    SevenDay,
    #[serde(rename = "seven_day_opus")]
    SevenDayOpus,
    #[serde(rename = "seven_day_sonnet")]
    SevenDaySonnet,
    #[serde(rename = "seven_day_overage_included")]
    SevenDayOverageIncluded,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LimitWindow {
    #[serde(rename = "pct", deserialize_with = "Option::deserialize")]
    pub pct: Option<f64>,
    #[serde(rename = "resetsAt", deserialize_with = "Option::deserialize")]
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Limits {
    #[serde(rename = "windows")]
    pub windows: BTreeMap<LimitKey, LimitWindow>,
    #[serde(rename = "status")]
    pub status: LimitsStatus,
    #[serde(rename = "type", deserialize_with = "Option::deserialize")]
    pub r#type: Option<String>,
    #[serde(rename = "resetsAt", deserialize_with = "Option::deserialize")]
    pub resets_at: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LimitsStatus {
    #[serde(rename = "allowed")]
    Allowed,
    #[serde(rename = "allowed_warning")]
    AllowedWarning,
    #[serde(rename = "rejected")]
    Rejected,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionOrigin {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "role")]
    pub role: SessionOriginRole,
    #[serde(rename = "actor")]
    pub actor: SessionOriginActor,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SessionOriginRole {
    #[serde(rename = "main")]
    Main,
    #[serde(rename = "child")]
    Child,
    #[serde(rename = "peer")]
    Peer,
    #[serde(rename = "call")]
    Call,
    #[serde(rename = "commander")]
    Commander,
    #[serde(rename = "delegated")]
    Delegated,
    #[serde(rename = "consult")]
    Consult,
    #[serde(rename = "approval")]
    Approval,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SessionOriginActor {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "agent")]
    Agent,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SessionKind {
    #[serde(rename = "commander")]
    Commander,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GroupMember {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "savedId", deserialize_with = "Option::deserialize")]
    pub saved_id: Option<String>,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "worktree", deserialize_with = "Option::deserialize")]
    pub worktree: Option<GroupMemberWorktree>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GroupMemberWorktree {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "repo")]
    pub repo: String,
    #[serde(rename = "branch")]
    pub branch: String,
    #[serde(rename = "sourceCwd", skip_serializing_if = "Option::is_none")]
    pub source_cwd: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionGroup {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "main")]
    pub main: GroupMember,
    #[serde(rename = "children")]
    pub children: Vec<GroupMember>,
    #[serde(rename = "entries")]
    pub entries: Vec<SessionGroupEntriesItem>,
    #[serde(rename = "revision")]
    pub revision: f64,
    #[serde(rename = "read")]
    pub read: f64,
    #[serde(rename = "touchedAt")]
    pub touched_at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionGroupEntriesItem {
    #[serde(rename = "seq")]
    pub seq: i64,
    #[serde(rename = "author")]
    pub author: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct GroupState {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "main")]
    pub main: GroupMember,
    #[serde(rename = "children")]
    pub children: Vec<GroupMember>,
    #[serde(rename = "revision")]
    pub revision: f64,
    #[serde(rename = "read")]
    pub read: f64,
    #[serde(rename = "touchedAt")]
    pub touched_at: f64,
    #[serde(rename = "unread")]
    pub unread: f64,
    #[serde(rename = "cleanupAt", deserialize_with = "Option::deserialize")]
    pub cleanup_at: Option<f64>,
    #[serde(rename = "cleanupNotice")]
    pub cleanup_notice: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WorkRoot {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "canContinue", skip_serializing_if = "Option::is_none")]
    pub can_continue: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionSummary {
    #[serde(rename = "mode")]
    pub mode: Mode,
    #[serde(rename = "model")]
    pub model: String,
    #[serde(rename = "effort")]
    pub effort: Effort,
    #[serde(rename = "speed", skip_serializing_if = "Option::is_none")]
    pub speed: Option<CodexSpeed>,
    #[serde(rename = "codexAgentSpeed", skip_serializing_if = "Option::is_none")]
    pub codex_agent_speed: Option<CodexSpeed>,
    #[serde(rename = "advisor", skip_serializing_if = "Option::is_none")]
    pub advisor: Option<bool>,
    #[serde(rename = "group", skip_serializing_if = "Option::is_none")]
    pub group: Option<SessionSummaryGroup>,
    #[serde(rename = "accountId", skip_serializing_if = "Option::is_none")]
    pub account_id: Option<String>,
    #[serde(rename = "accountName", skip_serializing_if = "Option::is_none")]
    pub account_name: Option<String>,
    #[serde(rename = "kind", skip_serializing_if = "Option::is_none")]
    pub kind: Option<SessionKind>,
    #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
    pub activity: Option<String>,
    #[serde(
        rename = "cost",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub cost: Option<Option<f64>>,
    #[serde(rename = "lastReply", skip_serializing_if = "Option::is_none")]
    pub last_reply: Option<String>,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "spoken", skip_serializing_if = "Option::is_none")]
    pub spoken: Option<String>,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "workRoots", skip_serializing_if = "Option::is_none")]
    pub work_roots: Option<Vec<WorkRoot>>,
    #[serde(rename = "state")]
    pub state: DockState,
    #[serde(rename = "needsYou")]
    pub needs_you: bool,
    #[serde(rename = "linkUnread", skip_serializing_if = "Option::is_none")]
    pub link_unread: Option<f64>,
    #[serde(rename = "background")]
    pub background: bool,
    #[serde(rename = "backgroundWork", skip_serializing_if = "Option::is_none")]
    pub background_work: Option<bool>,
    #[serde(rename = "lastActive")]
    pub last_active: i64,
    #[serde(rename = "doneAt")]
    pub done_at: f64,
    #[serde(rename = "mcp")]
    pub mcp: Vec<McpPack>,
    #[serde(
        rename = "browserChoice",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub browser_choice: Option<Option<BrowserChoice>>,
    #[serde(rename = "mcpCount", skip_serializing_if = "Option::is_none")]
    pub mcp_count: Option<SessionSummaryMcpCount>,
    #[serde(rename = "remote", skip_serializing_if = "Option::is_none")]
    pub remote: Option<RemoteState>,
    #[serde(rename = "interrupted", skip_serializing_if = "Option::is_none")]
    pub interrupted: Option<LiteralBool<true>>,
    #[serde(rename = "failed", skip_serializing_if = "Option::is_none")]
    pub failed: Option<LiteralBool<true>>,
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "caps")]
    pub caps: Caps,
    #[serde(rename = "fresh")]
    pub fresh: bool,
    #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
    pub parent: Option<BranchLink>,
    #[serde(rename = "branches", skip_serializing_if = "Option::is_none")]
    pub branches: Option<Vec<BranchLink>>,
    #[serde(rename = "worktree", skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    #[serde(rename = "worktreeRepo", skip_serializing_if = "Option::is_none")]
    pub worktree_repo: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionSummaryGroup {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "mainId")]
    pub main_id: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SessionSummaryMcpCount {
    #[serde(rename = "on")]
    pub on: f64,
    #[serde(rename = "bad")]
    pub bad: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BranchLink {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QuitWork {
    #[serde(rename = "sessions")]
    pub sessions: Vec<QuitWorkSessionsItem>,
    #[serde(rename = "runs")]
    pub runs: Vec<QuitWorkRunsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QuitWorkSessionsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "turn")]
    pub turn: bool,
    #[serde(rename = "agents")]
    pub agents: f64,
    #[serde(rename = "codex")]
    pub codex: f64,
    #[serde(rename = "procs")]
    pub procs: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QuitWorkRunsItem {
    #[serde(rename = "folder")]
    pub folder: String,
    #[serde(rename = "label")]
    pub label: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RemoteState {
    #[serde(rename = "state")]
    pub state: RemoteStateState,
    #[serde(rename = "url", deserialize_with = "Option::deserialize")]
    pub url: Option<String>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RemoteStateState {
    #[serde(rename = "connecting")]
    Connecting,
    #[serde(rename = "on")]
    On,
    #[serde(rename = "error")]
    Error,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LinkPeer {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "state")]
    pub state: LinkPeerState,
    #[serde(rename = "line", deserialize_with = "Option::deserialize")]
    pub line: Option<String>,
    #[serde(rename = "lastSeen")]
    pub last_seen: f64,
    #[serde(rename = "sameRepo")]
    pub same_repo: bool,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "files")]
    pub files: Vec<String>,
    #[serde(rename = "overlap")]
    pub overlap: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkPeerState {
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "offline")]
    Offline,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LinkFeedItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "from")]
    pub from: LinkFeedItemFrom,
    #[serde(rename = "author")]
    pub author: LinkFeedItemAuthor,
    #[serde(rename = "kind")]
    pub kind: LinkFeedItemKind,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "expiresAt", skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<f64>,
    #[serde(rename = "held", skip_serializing_if = "Option::is_none")]
    pub held: Option<LiteralBool<true>>,
    #[serde(rename = "delivered", skip_serializing_if = "Option::is_none")]
    pub delivered: Option<LiteralBool<true>>,
    #[serde(rename = "seen", skip_serializing_if = "Option::is_none")]
    pub seen: Option<LiteralBool<true>>,
    #[serde(rename = "draft", skip_serializing_if = "Option::is_none")]
    pub draft: Option<LiteralBool<true>>,
    #[serde(rename = "live", skip_serializing_if = "Option::is_none")]
    pub live: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkFeedItemFrom {
    #[serde(rename = "me")]
    Me,
    #[serde(rename = "peer")]
    Peer,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkFeedItemAuthor {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "app")]
    App,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkFeedItemKind {
    #[serde(rename = "note")]
    Note,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(rename = "tests")]
    Tests,
    #[serde(rename = "event")]
    Event,
    #[serde(rename = "secret")]
    Secret,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum LinkState {
    Case1 {
        #[serde(rename = "phase")]
        phase: LinkStateCase1Phase,
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "relay", skip_serializing_if = "Option::is_none")]
        relay: Option<String>,
        #[serde(rename = "expiresAt")]
        expires_at: f64,
        #[serde(rename = "request", deserialize_with = "Option::deserialize")]
        request: Option<LinkStateCase1Request>,
    },
    Error {
        #[serde(rename = "phase")]
        phase: LinkStateErrorPhase,
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "status")]
        status: LinkStateErrorStatus,
        #[serde(rename = "sas", deserialize_with = "Option::deserialize")]
        sas: Option<Vec<String>>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    Case3 {
        #[serde(rename = "phase")]
        phase: LinkStateCase3Phase,
        #[serde(rename = "peer")]
        peer: LinkPeer,
        #[serde(rename = "sas")]
        sas: Vec<String>,
        #[serde(rename = "feed")]
        feed: Vec<LinkFeedItem>,
        #[serde(rename = "agent")]
        agent: LinkAgentMode,
        #[serde(rename = "wake", skip_serializing_if = "Option::is_none")]
        wake: Option<LiteralBool<true>>,
    },
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkAgentMode {
    #[serde(rename = "off")]
    Off,
    #[serde(rename = "tell")]
    Tell,
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkStateCase1Phase {
    #[serde(rename = "inviting")]
    Inviting,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct LinkStateCase1Request {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "sas")]
    pub sas: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkStateErrorPhase {
    #[serde(rename = "joining")]
    Joining,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkStateErrorStatus {
    #[serde(rename = "connecting")]
    Connecting,
    #[serde(rename = "waiting-approval")]
    WaitingApproval,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum LinkStateCase3Phase {
    #[serde(rename = "linked")]
    Linked,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct McpPack {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "state", skip_serializing_if = "Option::is_none")]
    pub state: Option<McpPackState>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum McpPackState {
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "needs-auth")]
    NeedsAuth,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum McpGroup {
    #[serde(rename = "pack")]
    Pack,
    #[serde(rename = "user")]
    User,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "claudeai")]
    Claudeai,
    #[serde(rename = "plugin")]
    Plugin,
    #[serde(rename = "other")]
    Other,
    #[serde(rename = "builtin")]
    Builtin,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct McpRow {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "group")]
    pub group: McpGroup,
    #[serde(rename = "on")]
    pub on: bool,
    #[serde(rename = "locked", skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(rename = "active", skip_serializing_if = "Option::is_none")]
    pub active: Option<bool>,
    #[serde(rename = "state", skip_serializing_if = "Option::is_none")]
    pub state: Option<McpRowState>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "tools", skip_serializing_if = "Option::is_none")]
    pub tools: Option<f64>,
    #[serde(rename = "pending", skip_serializing_if = "Option::is_none")]
    pub pending: Option<LiteralBool<true>>,
    #[serde(rename = "needs", skip_serializing_if = "Option::is_none")]
    pub needs: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum McpRowState {
    Case1(McpRowStateCase1),
    Case2(McpRowStateCase2),
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum McpRowStateCase1 {
    #[serde(rename = "connected")]
    Connected,
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "needs-auth")]
    NeedsAuth,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum McpRowStateCase2 {
    #[serde(rename = "disabled")]
    Disabled,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum McpPhase {
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "restarting")]
    Restarting,
    #[serde(rename = "waiting")]
    Waiting,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct McpAuthReply {
    #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(rename = "manual", skip_serializing_if = "Option::is_none")]
    pub manual: Option<LiteralBool<true>>,
    #[serde(rename = "checked", skip_serializing_if = "Option::is_none")]
    pub checked: Option<LiteralBool<true>>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PastSession {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "lastModified")]
    pub last_modified: f64,
    #[serde(rename = "archived")]
    pub archived: bool,
    #[serde(rename = "provider")]
    pub provider: Provider,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SearchHit {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "lastModified")]
    pub last_modified: f64,
    #[serde(rename = "archived")]
    pub archived: bool,
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "source")]
    pub source: String,
    #[serde(rename = "snippet")]
    pub snippet: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AiHit {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "lastModified")]
    pub last_modified: f64,
    #[serde(rename = "archived")]
    pub archived: bool,
    #[serde(rename = "provider")]
    pub provider: Provider,
    #[serde(rename = "source")]
    pub source: String,
    #[serde(rename = "snippet")]
    pub snippet: String,
    #[serde(rename = "why")]
    pub why: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Folder {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "hasChildren")]
    pub has_children: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Dir {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
    pub branch: Option<String>,
    #[serde(rename = "hasChildren")]
    pub has_children: bool,
    #[serde(rename = "name")]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerminalAsk {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "tool")]
    pub tool: String,
    #[serde(rename = "summary")]
    pub summary: String,
    #[serde(rename = "command", skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "detail", skip_serializing_if = "Option::is_none")]
    pub detail: Option<DiffDetail>,
    #[serde(rename = "always")]
    pub always: bool,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerminalSession {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "name", deserialize_with = "Option::deserialize")]
    pub name: Option<String>,
    #[serde(rename = "state")]
    pub state: DockState,
    #[serde(rename = "lastActive")]
    pub last_active: i64,
    #[serde(rename = "asks")]
    pub asks: Vec<TerminalAsk>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TerminalHooksView {
    #[serde(rename = "installed")]
    pub installed: bool,
    #[serde(rename = "partial")]
    pub partial: bool,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum FolderMenuPlatform {
    #[serde(rename = "kde")]
    Kde,
    #[serde(rename = "gnome")]
    Gnome,
    #[serde(rename = "wsl")]
    Wsl,
    #[serde(rename = "mac")]
    Mac,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FolderMenuView {
    #[serde(rename = "platform", deserialize_with = "Option::deserialize")]
    pub platform: Option<FolderMenuPlatform>,
    #[serde(rename = "where")]
    pub r#where: String,
    #[serde(rename = "installed")]
    pub installed: bool,
    #[serde(rename = "partial")]
    pub partial: bool,
    #[serde(rename = "entries")]
    pub entries: Vec<String>,
    #[serde(rename = "note", deserialize_with = "Option::deserialize")]
    pub note: Option<String>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopInstallState {
    #[serde(rename = "phase")]
    pub phase: DesktopInstallStatePhase,
    #[serde(rename = "progress", skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    #[serde(rename = "message", skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(rename = "platform", skip_serializing_if = "Option::is_none")]
    pub platform: Option<DesktopInstallStatePlatform>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopInstallStatePhase {
    #[serde(rename = "checking")]
    Checking,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(rename = "downloading")]
    Downloading,
    #[serde(rename = "opening")]
    Opening,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopInstallStatePlatform {
    #[serde(rename = "linux")]
    Linux,
    #[serde(rename = "macos")]
    Macos,
    #[serde(rename = "wsl")]
    Wsl,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopInstallMessage {
    #[serde(rename = "type")]
    pub r#type: DesktopInstallMessageType,
    #[serde(rename = "state")]
    pub state: DesktopInstallState,
    #[serde(rename = "dismissed")]
    pub dismissed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopInstallMessageType {
    #[serde(rename = "desktop-install")]
    DesktopInstall,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum DesktopPart {
    #[serde(rename = "server")]
    Server,
    #[serde(rename = "web")]
    Web,
    #[serde(rename = "tauri")]
    Tauri,
    #[serde(rename = "native")]
    Native,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopPartVersion {
    #[serde(rename = "commit")]
    pub commit: String,
    #[serde(rename = "dirty")]
    pub dirty: bool,
    #[serde(rename = "builtAt")]
    pub built_at: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopShellBuild {
    #[serde(rename = "version")]
    pub version: String,
    #[serde(rename = "kind")]
    pub kind: DesktopShellBuildKind,
    #[serde(rename = "canRebuild")]
    pub can_rebuild: bool,
    #[serde(rename = "parts")]
    pub parts: BTreeMap<DesktopPart, DesktopPartVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopShellBuildKind {
    #[serde(rename = "source")]
    Source,
    #[serde(rename = "release")]
    Release,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopShellStatus {
    #[serde(rename = "phase")]
    pub phase: DesktopShellStatusPhase,
    #[serde(rename = "version", skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(rename = "progress", skip_serializing_if = "Option::is_none")]
    pub progress: Option<f64>,
    #[serde(rename = "message", skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(rename = "logPath", skip_serializing_if = "Option::is_none")]
    pub log_path: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopShellStatusPhase {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "checking")]
    Checking,
    #[serde(rename = "available")]
    Available,
    #[serde(rename = "latest")]
    Latest,
    #[serde(rename = "building")]
    Building,
    #[serde(rename = "downloading")]
    Downloading,
    #[serde(rename = "installing")]
    Installing,
    #[serde(rename = "restarting")]
    Restarting,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct DesktopShellMessage {
    #[serde(rename = "type")]
    pub r#type: DesktopShellMessageType,
    #[serde(rename = "build")]
    pub build: DesktopShellBuild,
    #[serde(rename = "status")]
    pub status: DesktopShellStatus,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum DesktopShellMessageType {
    #[serde(rename = "desktop-shell")]
    DesktopShell,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum ServerMessage {
    #[serde(rename = "link")]
    Link {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "link", deserialize_with = "Option::deserialize")]
        link: Option<LinkState>,
    },
    #[serde(rename = "practice")]
    Practice {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "view", deserialize_with = "Option::deserialize")]
        view: Option<PracticeView>,
    },
    #[serde(rename = "link-reveal")]
    LinkReveal {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "value", deserialize_with = "Option::deserialize")]
        value: Option<String>,
    },
    #[serde(rename = "link-env-result")]
    LinkEnvResult {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "ok")]
        ok: bool,
        #[serde(rename = "message")]
        message: String,
        #[serde(rename = "confirm", skip_serializing_if = "Option::is_none")]
        confirm: Option<ServerMessageLinkEnvResultConfirm>,
    },
    #[serde(rename = "link-secret-result")]
    LinkSecretResult {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "ok")]
        ok: bool,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "desktop-install")]
    DesktopInstall {
        #[serde(rename = "state")]
        state: DesktopInstallState,
        #[serde(rename = "dismissed")]
        dismissed: bool,
    },
    #[serde(rename = "desktop-shell")]
    DesktopShell {
        #[serde(rename = "build")]
        build: DesktopShellBuild,
        #[serde(rename = "status")]
        status: DesktopShellStatus,
    },
    #[serde(rename = "desktop-shell-unavailable")]
    DesktopShellUnavailable,
    #[serde(rename = "voice-audio")]
    VoiceAudio(ServerMessageVoiceAudio),
    #[serde(rename = "run-folder")]
    RunFolder {
        #[serde(rename = "folder")]
        folder: RunFolder,
    },
    #[serde(rename = "run-stats")]
    RunStats {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "stats")]
        stats: Vec<ServerMessageRunStatsStatsItem>,
    },
    #[serde(rename = "run-log")]
    RunLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "run-full-log")]
    RunFullLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "events")]
    Events {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "events")]
        events: Vec<SeqEvent>,
        #[serde(rename = "replace", skip_serializing_if = "Option::is_none")]
        replace: Option<LiteralBool<true>>,
        #[serde(
            rename = "older",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        older: Option<Option<i64>>,
        #[serde(rename = "status", skip_serializing_if = "Option::is_none")]
        status: Option<Status>,
    },
    #[serde(rename = "peek-events")]
    PeekEvents {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "events")]
        events: Vec<SeqEvent>,
        #[serde(rename = "replace", skip_serializing_if = "Option::is_none")]
        replace: Option<LiteralBool<true>>,
    },
    #[serde(rename = "history")]
    History {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "before")]
        before: i64,
        #[serde(rename = "events")]
        events: Vec<SeqEvent>,
        #[serde(rename = "older", deserialize_with = "Option::deserialize")]
        older: Option<i64>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "history-found")]
    HistoryFound {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "hits")]
        hits: Vec<FindHit>,
        #[serde(rename = "more")]
        more: bool,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "hello")]
    Hello {
        #[serde(rename = "serverId")]
        server_id: String,
        #[serde(rename = "reset")]
        reset: bool,
        #[serde(rename = "sessionId", deserialize_with = "Option::deserialize")]
        session_id: Option<String>,
        #[serde(rename = "found")]
        found: bool,
        #[serde(rename = "defaults")]
        defaults: Settings,
        #[serde(rename = "browserKey")]
        browser_key: String,
        #[serde(rename = "protocol", skip_serializing_if = "Option::is_none")]
        protocol: Option<f64>,
        #[serde(rename = "nativeCall", skip_serializing_if = "Option::is_none")]
        native_call: Option<LiteralBool<true>>,
    },
    #[serde(rename = "sessions")]
    Sessions {
        #[serde(rename = "open")]
        open: Vec<SessionSummary>,
        #[serde(rename = "commander", skip_serializing_if = "Option::is_none")]
        commander: Option<bool>,
    },
    #[serde(rename = "groups")]
    Groups {
        #[serde(rename = "groups")]
        groups: Vec<GroupState>,
    },
    #[serde(rename = "group-summary")]
    GroupSummary {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "commander-log")]
    CommanderLog {
        #[serde(rename = "entries")]
        entries: Vec<CommanderLogEntry>,
    },
    #[serde(rename = "terminal")]
    Terminal {
        #[serde(rename = "sessions")]
        sessions: Vec<TerminalSession>,
    },
    #[serde(rename = "terminal-hooks")]
    TerminalHooks {
        #[serde(rename = "hooks")]
        hooks: TerminalHooksView,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<ServerMessageTerminalHooksReply>,
    },
    #[serde(rename = "terminal-hooks-preview")]
    TerminalHooksPreview {
        #[serde(rename = "on")]
        on: bool,
        #[serde(rename = "diff", deserialize_with = "Option::deserialize")]
        diff: Option<DiffDetail>,
        #[serde(rename = "base")]
        base: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "folder-menu")]
    FolderMenu {
        #[serde(rename = "menu")]
        menu: FolderMenuView,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<ServerMessageFolderMenuReply>,
    },
    #[serde(rename = "open-folder")]
    OpenFolder {
        #[serde(rename = "cwd")]
        cwd: String,
        #[serde(rename = "resume", deserialize_with = "Option::deserialize")]
        resume: Option<String>,
    },
    #[serde(rename = "dev-urls")]
    DevUrls {
        #[serde(rename = "cwd")]
        cwd: String,
        #[serde(rename = "urls")]
        urls: Vec<String>,
    },
    #[serde(rename = "past")]
    Past {
        #[serde(rename = "sessions")]
        sessions: Vec<PastSession>,
        #[serde(rename = "folders")]
        folders: Vec<Folder>,
        #[serde(rename = "home")]
        home: String,
    },
    #[serde(rename = "opened")]
    Opened {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "widget", skip_serializing_if = "Option::is_none")]
        widget: Option<LiteralBool<true>>,
    },
    #[serde(rename = "dirs")]
    Dirs(ServerMessageDirs),
    #[serde(rename = "found")]
    Found {
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "dirs")]
        dirs: Vec<Dir>,
    },
    #[serde(rename = "search-found")]
    SearchFound {
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "cwd", deserialize_with = "Option::deserialize")]
        cwd: Option<String>,
        #[serde(rename = "hits")]
        hits: Vec<SearchHit>,
        #[serde(rename = "indexing")]
        indexing: bool,
    },
    #[serde(rename = "search-ai-found")]
    SearchAiFound {
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "cwd", deserialize_with = "Option::deserialize")]
        cwd: Option<String>,
        #[serde(rename = "hits")]
        hits: Vec<AiHit>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "notice")]
    Notice {
        #[serde(rename = "message")]
        message: String,
        #[serde(rename = "tone", skip_serializing_if = "Option::is_none")]
        tone: Option<ServerMessageNoticeTone>,
        #[serde(rename = "unsent", skip_serializing_if = "Option::is_none")]
        unsent: Option<String>,
        #[serde(rename = "restore", skip_serializing_if = "Option::is_none")]
        restore: Option<LiteralBool<true>>,
    },
    #[serde(rename = "bye")]
    Bye,
    #[serde(rename = "quitting")]
    Quitting,
    #[serde(rename = "quit-check")]
    QuitCheck {
        #[serde(rename = "work")]
        work: QuitWork,
    },
    #[serde(rename = "pong")]
    Pong,
    #[serde(rename = "mode-switch")]
    ModeSwitch {
        #[serde(rename = "to")]
        to: ServerMessageModeSwitchTo,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "panel")]
    Panel {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "active")]
        active: bool,
        #[serde(rename = "full")]
        full: bool,
        #[serde(rename = "agents")]
        agents: Vec<AgentRow>,
        #[serde(rename = "procs")]
        procs: Vec<ProcRow>,
        #[serde(rename = "agentOrder", skip_serializing_if = "Option::is_none")]
        agent_order: Option<Vec<String>>,
        #[serde(rename = "procOrder", skip_serializing_if = "Option::is_none")]
        proc_order: Option<Vec<String>>,
    },
    #[serde(rename = "agent-detail")]
    AgentDetail {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "detail", deserialize_with = "Option::deserialize")]
        detail: Option<AgentText>,
    },
    #[serde(rename = "tool-output")]
    ToolOutput {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "lines", deserialize_with = "Option::deserialize")]
        lines: Option<Vec<String>>,
        #[serde(rename = "more")]
        more: bool,
    },
    #[serde(rename = "context-detail")]
    ContextDetail {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "category")]
        category: String,
        #[serde(rename = "at")]
        at: f64,
        #[serde(rename = "items", deserialize_with = "Option::deserialize")]
        items: Option<Vec<ContextDetail>>,
    },
    #[serde(rename = "proc-log")]
    ProcLog {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "taskId")]
        task_id: String,
        #[serde(rename = "ended")]
        ended: bool,
        #[serde(rename = "sources")]
        sources: Vec<LogSourceInfo>,
        #[serde(rename = "shown")]
        shown: String,
        #[serde(rename = "source")]
        source: LogSource,
        #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(rename = "truncated", skip_serializing_if = "Option::is_none")]
        truncated: Option<bool>,
        #[serde(rename = "quiet", deserialize_with = "Option::deserialize")]
        quiet: Option<ServerMessageProcLogQuiet>,
    },
    #[serde(rename = "map")]
    Map {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "cutTurn", skip_serializing_if = "Option::is_none")]
        cut_turn: Option<ServerMessageMapCutTurn>,
        #[serde(rename = "chapters")]
        chapters: Vec<Chapter>,
        #[serde(rename = "now")]
        now: String,
        #[serde(rename = "need")]
        need: bool,
        #[serde(rename = "headsUps")]
        heads_ups: Vec<HeadsUp>,
        #[serde(rename = "usage")]
        usage: SessionUsage,
        #[serde(rename = "handoff", deserialize_with = "Option::deserialize")]
        handoff: Option<HandoffState>,
        #[serde(rename = "toasts")]
        toasts: Vec<Toast>,
        #[serde(rename = "above", deserialize_with = "Option::deserialize")]
        above: Option<UiNode>,
        #[serde(rename = "skills")]
        skills: Vec<ActiveSkill>,
        #[serde(rename = "cmdr", skip_serializing_if = "Option::is_none")]
        cmdr: Option<CommanderRows>,
        #[serde(rename = "cmdrAuto", skip_serializing_if = "Option::is_none")]
        cmdr_auto: Option<bool>,
        #[serde(rename = "groupAsks", skip_serializing_if = "Option::is_none")]
        group_asks: Option<Vec<PinnedAsk>>,
        #[serde(rename = "full")]
        full: bool,
        #[serde(rename = "chapterOrder", skip_serializing_if = "Option::is_none")]
        chapter_order: Option<Vec<String>>,
        #[serde(rename = "cmdrOrder", skip_serializing_if = "Option::is_none")]
        cmdr_order: Option<ServerMessageMapCmdrOrder>,
        #[serde(rename = "groupAskOrder", skip_serializing_if = "Option::is_none")]
        group_ask_order: Option<Vec<String>>,
    },
    #[serde(rename = "limits")]
    Limits {
        #[serde(rename = "limits")]
        limits: Limits,
        #[serde(rename = "accountId", skip_serializing_if = "Option::is_none")]
        account_id: Option<String>,
    },
    #[serde(rename = "replay")]
    Replay {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "pages")]
        pages: Vec<ReplayPage>,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(rename = "quiz", skip_serializing_if = "Option::is_none")]
        quiz: Option<String>,
        #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
        theme: Option<ServerMessageReplayTheme>,
    },
    #[serde(rename = "voice")]
    Voice {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "reply")]
        reply: String,
        #[serde(rename = "state")]
        state: VoiceState,
        #[serde(rename = "url", deserialize_with = "Option::deserialize")]
        url: Option<String>,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "words")]
        words: f64,
    },
    #[serde(rename = "replay-voice")]
    ReplayVoice {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "state")]
        state: ServerMessageReplayVoiceState,
        #[serde(rename = "step", deserialize_with = "Option::deserialize")]
        step: Option<ServerMessageReplayVoiceStep>,
        #[serde(rename = "url", deserialize_with = "Option::deserialize")]
        url: Option<String>,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "words")]
        words: f64,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "voice-on")]
    VoiceOn {
        #[serde(rename = "on", deserialize_with = "Option::deserialize")]
        on: Option<bool>,
        #[serde(rename = "available", skip_serializing_if = "Option::is_none")]
        available: Option<bool>,
        #[serde(rename = "kokoro", skip_serializing_if = "Option::is_none")]
        kokoro: Option<bool>,
    },
    #[serde(rename = "speaker")]
    Speaker {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "voice-line")]
    VoiceLine {
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "glitch")]
        glitch: bool,
        #[serde(rename = "url", deserialize_with = "Option::deserialize")]
        url: Option<String>,
    },
    #[serde(rename = "stt")]
    Stt {
        #[serde(rename = "state")]
        state: SttState,
        #[serde(rename = "take", skip_serializing_if = "Option::is_none")]
        take: Option<f64>,
        #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "cancelled", skip_serializing_if = "Option::is_none")]
        cancelled: Option<LiteralBool<true>>,
    },
    #[serde(rename = "call")]
    Call {
        #[serde(rename = "transport", skip_serializing_if = "Option::is_none")]
        transport: Option<ServerMessageCallTransport>,
        #[serde(rename = "media", skip_serializing_if = "Option::is_none")]
        media: Option<HelperMedia>,
        #[serde(rename = "helperOffer", skip_serializing_if = "Option::is_none")]
        helper_offer: Option<f64>,
        #[serde(rename = "fallback", skip_serializing_if = "Option::is_none")]
        fallback: Option<ServerMessageCallFallback>,
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "state")]
        state: CallState,
        #[serde(rename = "sdp", skip_serializing_if = "Option::is_none")]
        sdp: Option<String>,
        #[serde(rename = "offer", skip_serializing_if = "Option::is_none")]
        offer: Option<f64>,
        #[serde(rename = "line", skip_serializing_if = "Option::is_none")]
        line: Option<CallLine>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "file", skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        #[serde(rename = "report", skip_serializing_if = "Option::is_none")]
        report: Option<CallReport>,
        #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
        activity: Option<CallActivity>,
        #[serde(rename = "busy", skip_serializing_if = "Option::is_none")]
        busy: Option<bool>,
        #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
        usage: Option<CallUsage>,
        #[serde(rename = "chime", skip_serializing_if = "Option::is_none")]
        chime: Option<LiteralBool<true>>,
        #[serde(rename = "held", skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    #[serde(rename = "call-levels")]
    CallLevels {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "mic")]
        mic: f64,
        #[serde(rename = "out")]
        out: f64,
    },
    #[serde(rename = "connect-status")]
    ConnectStatus {
        #[serde(rename = "status")]
        status: ConnectStatus,
    },
    #[serde(rename = "login")]
    Login {
        #[serde(rename = "login")]
        login: LoginState,
    },
    #[serde(rename = "claude-accounts")]
    ClaudeAccounts {
        #[serde(rename = "accounts")]
        accounts: Vec<ClaudeAccountView>,
    },
    #[serde(rename = "claude-account-login")]
    ClaudeAccountLogin {
        #[serde(rename = "accountId")]
        account_id: String,
        #[serde(rename = "login")]
        login: LoginState,
    },
    #[serde(rename = "codex-status")]
    CodexStatus {
        #[serde(rename = "status")]
        status: CodexStatus,
    },
    #[serde(rename = "codex-login")]
    CodexLogin {
        #[serde(rename = "login")]
        login: CodexLoginState,
    },
    #[serde(rename = "codex-models")]
    CodexModels {
        #[serde(rename = "models")]
        models: Vec<CodexModel>,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "codex-agent-fast")]
    CodexAgentFast {
        #[serde(rename = "sessionId", deserialize_with = "Option::deserialize")]
        session_id: Option<String>,
        #[serde(rename = "installed")]
        installed: bool,
        #[serde(rename = "available")]
        available: bool,
    },
    #[serde(rename = "claude-models")]
    ClaudeModels {
        #[serde(rename = "models")]
        models: Vec<ClaudeModel>,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "opencode-status")]
    OpencodeStatus {
        #[serde(rename = "status")]
        status: OpencodeStatus,
    },
    #[serde(rename = "opencode-models")]
    OpencodeModels {
        #[serde(rename = "models")]
        models: Vec<OpencodeModel>,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "call-voices")]
    CallVoices {
        #[serde(rename = "voices")]
        voices: Vec<String>,
    },
    #[serde(rename = "voice-preview-status")]
    VoicePreviewStatus {
        #[serde(rename = "usable")]
        usable: bool,
    },
    #[serde(rename = "voice-preview")]
    VoicePreview {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "state")]
        state: ServerMessageVoicePreviewState,
        #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "settings")]
    Settings {
        #[serde(rename = "settings")]
        settings: SettingsView,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<ServerMessageSettingsReply>,
    },
    #[serde(rename = "open-surface-result")]
    OpenSurfaceResult {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "engine-switch-result")]
    EngineSwitchResult {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(rename = "later", skip_serializing_if = "Option::is_none")]
        later: Option<bool>,
    },
    #[serde(rename = "engine-opened")]
    EngineOpened {
        #[serde(rename = "mode")]
        mode: OpenMode,
        #[serde(rename = "gen")]
        r#gen: f64,
    },
    #[serde(rename = "settings-result")]
    SettingsResult {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "req")]
        req: String,
        #[serde(rename = "settings")]
        settings: Settings,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
    },
    #[serde(rename = "perf")]
    Perf {
        #[serde(rename = "perf")]
        perf: PerfProfile,
        #[serde(rename = "chosen")]
        chosen: bool,
    },
    #[serde(rename = "machine")]
    Machine {
        #[serde(rename = "facts")]
        facts: MachineFacts,
    },
    #[serde(rename = "explain-answer")]
    ExplainAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "explain-drawing")]
    ExplainDrawing {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "svg")]
        svg: String,
    },
    #[serde(rename = "explain-error")]
    ExplainError {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "error")]
        error: String,
    },
    #[serde(rename = "ui-prompt")]
    UiPrompt {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "op")]
        op: UiPromptOp,
        #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
    },
    #[serde(rename = "commands")]
    Commands {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "commands")]
        commands: Vec<SlashItem>,
    },
    #[serde(rename = "mcp")]
    Mcp {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "servers")]
        servers: Vec<McpRow>,
        #[serde(rename = "live")]
        live: bool,
        #[serde(rename = "phase", skip_serializing_if = "Option::is_none")]
        phase: Option<McpPhase>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "mcp-auth")]
    McpAuth {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "server")]
        server: String,
        #[serde(rename = "url", skip_serializing_if = "Option::is_none")]
        url: Option<String>,
        #[serde(rename = "manual", skip_serializing_if = "Option::is_none")]
        manual: Option<LiteralBool<true>>,
        #[serde(rename = "checked", skip_serializing_if = "Option::is_none")]
        checked: Option<LiteralBool<true>>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "tree")]
    Tree(ServerMessageTree),
    #[serde(rename = "tree-file")]
    TreeFile {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "text", deserialize_with = "Option::deserialize")]
        text: Option<String>,
        #[serde(rename = "size")]
        size: f64,
        #[serde(rename = "binary")]
        binary: bool,
        #[serde(rename = "tooLarge")]
        too_large: bool,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "tree-found")]
    TreeFound(ServerMessageTreeFound),
    #[serde(rename = "changes-detail")]
    ChangesDetail {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "diff", deserialize_with = "Option::deserialize")]
        diff: Option<FileDiff>,
    },
    #[serde(rename = "changes-reverted")]
    ChangesReverted {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "req")]
        req: String,
        #[serde(rename = "error", deserialize_with = "Option::deserialize")]
        error: Option<String>,
        #[serde(rename = "undo", deserialize_with = "Option::deserialize")]
        undo: Option<String>,
    },
    #[serde(rename = "changes-indexed")]
    ChangesIndexed {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "req")]
        req: String,
        #[serde(rename = "files")]
        files: Vec<ChangeIndexFile>,
    },
    #[serde(rename = "changes-context-lines")]
    ChangesContextLines {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "from")]
        from: f64,
        #[serde(rename = "lines", deserialize_with = "Option::deserialize")]
        lines: Option<Vec<String>>,
    },
    #[serde(rename = "mentions")]
    Mentions {
        #[serde(rename = "req")]
        req: String,
        #[serde(rename = "entries")]
        entries: Vec<MentionEntry>,
        #[serde(rename = "more")]
        more: bool,
        #[serde(rename = "abs", skip_serializing_if = "Option::is_none")]
        abs: Option<String>,
        #[serde(rename = "base", skip_serializing_if = "Option::is_none")]
        base: Option<String>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "skills")]
    Skills {
        #[serde(rename = "catalog")]
        catalog: SkillCatalog,
        #[serde(rename = "used")]
        used: Vec<SkillUse>,
    },
    #[serde(rename = "skills-suggest-step")]
    SkillsSuggestStep {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "step")]
        step: f64,
    },
    #[serde(rename = "skills-suggested")]
    SkillsSuggested {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "picks")]
        picks: Vec<SkillPick>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "skills-organize-progress")]
    SkillsOrganizeProgress {
        #[serde(rename = "done")]
        done: f64,
        #[serde(rename = "total")]
        total: f64,
    },
    #[serde(rename = "skills-organized")]
    SkillsOrganized {
        #[serde(rename = "found")]
        found: f64,
        #[serde(rename = "checked")]
        checked: f64,
        #[serde(rename = "sorted", skip_serializing_if = "Option::is_none")]
        sorted: Option<f64>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "watch-timeline")]
    WatchTimeline {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "entries")]
        entries: Vec<WatchEntry>,
        #[serde(rename = "page", deserialize_with = "Option::deserialize")]
        page: Option<f64>,
        #[serde(rename = "before", deserialize_with = "Option::deserialize")]
        before: Option<i64>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
        #[serde(rename = "subs", skip_serializing_if = "Option::is_none")]
        subs: Option<Vec<WatchSub>>,
    },
    #[serde(rename = "watch-subs")]
    WatchSubs {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "subs")]
        subs: Vec<WatchSub>,
    },
    #[serde(rename = "agent-activity")]
    AgentActivity {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "subs")]
        subs: Vec<WatchSub>,
    },
    #[serde(untagged)]
    Event(SeqEvent),
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ServerMessage, sequence);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "state")]
pub enum ServerMessageVoiceAudio {
    #[serde(rename = "start")]
    Start {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "voice", deserialize_with = "Option::deserialize")]
        voice: Option<String>,
        #[serde(rename = "token")]
        token: String,
        #[serde(rename = "timeoutMs")]
        timeout_ms: f64,
        #[serde(rename = "maxBytes")]
        max_bytes: f64,
        #[serde(rename = "tailMs")]
        tail_ms: f64,
    },
    #[serde(rename = "answer")]
    Answer {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "sdp")]
        sdp: String,
    },
    #[serde(rename = "stop")]
    Stop {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ServerMessageVoiceAudio);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageRunStatsStatsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "ports")]
    pub ports: Vec<f64>,
    #[serde(rename = "mb", deserialize_with = "Option::deserialize")]
    pub mb: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageTerminalHooksReply {
    #[serde(rename = "req")]
    pub req: String,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "backup", deserialize_with = "Option::deserialize")]
    pub backup: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageFolderMenuReply {
    #[serde(rename = "req")]
    pub req: String,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ServerMessageDirs {
    Case1 {
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "branch", deserialize_with = "Option::deserialize")]
        branch: Option<String>,
        #[serde(rename = "dirs")]
        dirs: Vec<Dir>,
    },
    Error {
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "error")]
        error: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageLinkEnvResultConfirm {
    #[serde(rename = "replace")]
    Replace,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageNoticeTone {
    #[serde(rename = "info")]
    Info,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageModeSwitchTo {
    #[serde(rename = "bubble")]
    Bubble,
    #[serde(rename = "app")]
    App,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageProcLogQuiet {
    #[serde(rename = "ms")]
    pub ms: f64,
    #[serde(rename = "exact")]
    pub exact: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageMapCutTurn {
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "pending")]
    pub pending: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageMapCmdrOrder {
    #[serde(rename = "asks", skip_serializing_if = "Option::is_none")]
    pub asks: Option<Vec<String>>,
    #[serde(rename = "agents", skip_serializing_if = "Option::is_none")]
    pub agents: Option<Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageReplayTheme {
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageReplayVoiceState {
    #[serde(rename = "preparing")]
    Preparing,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "dropped")]
    Dropped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageReplayVoiceStep {
    #[serde(rename = "script")]
    Script,
    #[serde(rename = "audio")]
    Audio,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageCallTransport {
    #[serde(rename = "helper")]
    Helper,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageCallFallback {
    #[serde(rename = "browser")]
    Browser,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ServerMessageVoicePreviewState {
    #[serde(rename = "preparing")]
    Preparing,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ServerMessageSettingsReply {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ServerMessageTree {
    Case1 {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "entries")]
        entries: Vec<TreeEntry>,
        #[serde(rename = "more")]
        more: f64,
    },
    Error {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "error")]
        error: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ServerMessageTreeFound {
    Case1 {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "paths")]
        paths: Vec<String>,
        #[serde(rename = "more")]
        more: bool,
        #[serde(rename = "git")]
        git: bool,
    },
    Error {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "error")]
        error: String,
    },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AgentActivityMessage {
    #[serde(rename = "type")]
    pub r#type: AgentActivityMessageType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "subs")]
    pub subs: Vec<WatchSub>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum AgentActivityMessageType {
    #[serde(rename = "agent-activity")]
    AgentActivity,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WatchTimelineMessage {
    #[serde(rename = "type")]
    pub r#type: WatchTimelineMessageType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "entries")]
    pub entries: Vec<WatchEntry>,
    #[serde(rename = "page", deserialize_with = "Option::deserialize")]
    pub page: Option<f64>,
    #[serde(rename = "before", deserialize_with = "Option::deserialize")]
    pub before: Option<i64>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "subs", skip_serializing_if = "Option::is_none")]
    pub subs: Option<Vec<WatchSub>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum WatchTimelineMessageType {
    #[serde(rename = "watch-timeline")]
    WatchTimeline,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct WatchSubsMessage {
    #[serde(rename = "type")]
    pub r#type: WatchSubsMessageType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "subs")]
    pub subs: Vec<WatchSub>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum WatchSubsMessageType {
    #[serde(rename = "watch-subs")]
    WatchSubs,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct MentionEntry {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "dir")]
    pub dir: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TreeEntry {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "dir")]
    pub dir: bool,
    #[serde(rename = "link", skip_serializing_if = "Option::is_none")]
    pub link: Option<LiteralBool<true>>,
    #[serde(rename = "ignored", skip_serializing_if = "Option::is_none")]
    pub ignored: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct TreeFile {
    #[serde(rename = "text", deserialize_with = "Option::deserialize")]
    pub text: Option<String>,
    #[serde(rename = "size")]
    pub size: f64,
    #[serde(rename = "binary")]
    pub binary: bool,
    #[serde(rename = "tooLarge")]
    pub too_large: bool,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SlashItem {
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "hint")]
    pub hint: String,
    #[serde(rename = "aliases", skip_serializing_if = "Option::is_none")]
    pub aliases: Option<Vec<String>>,
    #[serde(rename = "skill", skip_serializing_if = "Option::is_none")]
    pub skill: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SkillOriginKind {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "project")]
    Project,
    #[serde(rename = "plugin")]
    Plugin,
    #[serde(rename = "synced")]
    Synced,
    #[serde(rename = "codex")]
    Codex,
    #[serde(rename = "codex-plugin")]
    CodexPlugin,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillOrigin {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "kind")]
    pub kind: SkillOriginKind,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillInfo {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "desc")]
    pub desc: String,
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "origin")]
    pub origin: String,
    #[serde(rename = "parent", skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(rename = "cmd", skip_serializing_if = "Option::is_none")]
    pub cmd: Option<String>,
    #[serde(rename = "link", skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(rename = "author", skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(rename = "authorInferred", skip_serializing_if = "Option::is_none")]
    pub author_inferred: Option<LiteralBool<true>>,
    #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillCatalog {
    #[serde(rename = "origins")]
    pub origins: Vec<SkillOrigin>,
    #[serde(rename = "skills")]
    pub skills: Vec<SkillInfo>,
    #[serde(rename = "authorsPending")]
    pub authors_pending: f64,
    #[serde(rename = "themesPending")]
    pub themes_pending: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillUse {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(rename = "count")]
    pub count: f64,
    #[serde(rename = "last")]
    pub last: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillDeep {
    #[serde(rename = "note")]
    pub note: String,
    #[serde(rename = "recent")]
    pub recent: bool,
    #[serde(rename = "summary")]
    pub summary: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SkillPick {
    #[serde(rename = "key")]
    pub key: String,
    #[serde(rename = "why")]
    pub why: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExplainTurn {
    #[serde(rename = "question")]
    pub question: String,
    #[serde(rename = "text")]
    pub text: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ExplainBase {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "thread")]
    pub thread: String,
    #[serde(rename = "index")]
    pub index: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum ExplainEvent {
    #[serde(rename = "explain-answer")]
    ExplainAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "explain-drawing")]
    ExplainDrawing {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "svg")]
        svg: String,
    },
    #[serde(rename = "explain-error")]
    ExplainError {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "error")]
        error: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ExplainEvent);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum VoiceState {
    #[serde(rename = "preparing")]
    Preparing,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "dropped")]
    Dropped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct VoiceClip {
    #[serde(rename = "type")]
    pub r#type: VoiceClipType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "reply")]
    pub reply: String,
    #[serde(rename = "state")]
    pub state: VoiceState,
    #[serde(rename = "url", deserialize_with = "Option::deserialize")]
    pub url: Option<String>,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "words")]
    pub words: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum VoiceClipType {
    #[serde(rename = "voice")]
    Voice,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReplayVoice {
    #[serde(rename = "type")]
    pub r#type: ReplayVoiceType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "state")]
    pub state: ReplayVoiceState,
    #[serde(rename = "step", deserialize_with = "Option::deserialize")]
    pub step: Option<ReplayVoiceStep>,
    #[serde(rename = "url", deserialize_with = "Option::deserialize")]
    pub url: Option<String>,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "words")]
    pub words: f64,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ReplayVoiceType {
    #[serde(rename = "replay-voice")]
    ReplayVoice,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ReplayVoiceState {
    #[serde(rename = "preparing")]
    Preparing,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "dropped")]
    Dropped,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ReplayVoiceStep {
    #[serde(rename = "script")]
    Script,
    #[serde(rename = "audio")]
    Audio,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SttState {
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "recording")]
    Recording,
    #[serde(rename = "transcribing")]
    Transcribing,
    #[serde(rename = "unavailable")]
    Unavailable,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SttMessage {
    #[serde(rename = "type")]
    pub r#type: SttMessageType,
    #[serde(rename = "state")]
    pub state: SttState,
    #[serde(rename = "take", skip_serializing_if = "Option::is_none")]
    pub take: Option<f64>,
    #[serde(rename = "text", skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "cancelled", skip_serializing_if = "Option::is_none")]
    pub cancelled: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum SttMessageType {
    #[serde(rename = "stt")]
    Stt,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallState {
    #[serde(rename = "connecting")]
    Connecting,
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "reconnecting")]
    Reconnecting,
    #[serde(rename = "ended")]
    Ended,
    #[serde(rename = "error")]
    Error,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallLine {
    #[serde(rename = "role")]
    pub role: CallLineRole,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallLineRole {
    #[serde(rename = "user")]
    User,
    #[serde(rename = "assistant")]
    Assistant,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "state")]
pub enum CallReport {
    #[serde(rename = "working")]
    Working,
    #[serde(rename = "ready")]
    Ready {
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "file")]
        file: String,
    },
    #[serde(rename = "failed")]
    Failed {
        #[serde(rename = "error")]
        error: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(CallReport);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallRtEvent {
    #[serde(rename = "age")]
    pub age: f64,
    #[serde(rename = "type")]
    pub r#type: String,
    #[serde(rename = "deltas", skip_serializing_if = "Option::is_none")]
    pub deltas: Option<f64>,
    #[serde(rename = "response", skip_serializing_if = "Option::is_none")]
    pub response: Option<String>,
    #[serde(rename = "status", skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(rename = "reason", skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(rename = "items", skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<String>>,
    #[serde(rename = "item", skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(rename = "role", skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(rename = "name", skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "code", skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallActivity {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "kind")]
    pub kind: CallActivityKind,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "title", skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(rename = "state")]
    pub state: CallActivityState,
    #[serde(rename = "at")]
    pub at: f64,
    #[serde(rename = "until", skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
    pub usage: Option<CallActivityUsage>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallActivityKind {
    #[serde(rename = "request")]
    Request,
    #[serde(rename = "step")]
    Step,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "command")]
    Command,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallActivityState {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallActivityUsage {
    #[serde(rename = "input")]
    pub input: f64,
    #[serde(rename = "cached")]
    pub cached: f64,
    #[serde(rename = "output")]
    pub output: f64,
    #[serde(rename = "ms", deserialize_with = "Option::deserialize")]
    pub ms: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallUsage {
    #[serde(rename = "agentInput")]
    pub agent_input: f64,
    #[serde(rename = "agentCached")]
    pub agent_cached: f64,
    #[serde(rename = "agentOutput")]
    pub agent_output: f64,
    #[serde(rename = "limitAtStart", deserialize_with = "Option::deserialize")]
    pub limit_at_start: Option<f64>,
    #[serde(rename = "limitNow", deserialize_with = "Option::deserialize")]
    pub limit_now: Option<f64>,
    #[serde(rename = "credits", deserialize_with = "Option::deserialize")]
    pub credits: Option<f64>,
    #[serde(rename = "usd", deserialize_with = "Option::deserialize")]
    pub usd: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct CallMessage {
    #[serde(rename = "transport", skip_serializing_if = "Option::is_none")]
    pub transport: Option<CallMessageTransport>,
    #[serde(rename = "media", skip_serializing_if = "Option::is_none")]
    pub media: Option<HelperMedia>,
    #[serde(rename = "helperOffer", skip_serializing_if = "Option::is_none")]
    pub helper_offer: Option<f64>,
    #[serde(rename = "fallback", skip_serializing_if = "Option::is_none")]
    pub fallback: Option<CallMessageFallback>,
    #[serde(rename = "type")]
    pub r#type: CallMessageType,
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "callId")]
    pub call_id: String,
    #[serde(rename = "state")]
    pub state: CallState,
    #[serde(rename = "sdp", skip_serializing_if = "Option::is_none")]
    pub sdp: Option<String>,
    #[serde(rename = "offer", skip_serializing_if = "Option::is_none")]
    pub offer: Option<f64>,
    #[serde(rename = "line", skip_serializing_if = "Option::is_none")]
    pub line: Option<CallLine>,
    #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(rename = "file", skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(rename = "report", skip_serializing_if = "Option::is_none")]
    pub report: Option<CallReport>,
    #[serde(rename = "activity", skip_serializing_if = "Option::is_none")]
    pub activity: Option<CallActivity>,
    #[serde(rename = "busy", skip_serializing_if = "Option::is_none")]
    pub busy: Option<bool>,
    #[serde(rename = "usage", skip_serializing_if = "Option::is_none")]
    pub usage: Option<CallUsage>,
    #[serde(rename = "chime", skip_serializing_if = "Option::is_none")]
    pub chime: Option<LiteralBool<true>>,
    #[serde(rename = "held", skip_serializing_if = "Option::is_none")]
    pub held: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallMessageTransport {
    #[serde(rename = "helper")]
    Helper,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallMessageFallback {
    #[serde(rename = "browser")]
    Browser,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CallMessageType {
    #[serde(rename = "call")]
    Call,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct HelperMedia {
    #[serde(rename = "offer")]
    pub offer: f64,
    #[serde(rename = "peer")]
    pub peer: RTCPeerConnectionState,
    #[serde(rename = "playback")]
    pub playback: HelperMediaPlayback,
    #[serde(rename = "muted")]
    pub muted: bool,
    #[serde(rename = "seq")]
    pub seq: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum HelperMediaPlayback {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "playing")]
    Playing,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum HelperClientMessage {
    #[serde(rename = "helper-hello")]
    HelperHello {
        #[serde(rename = "version")]
        version: LiteralInt<1>,
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "token")]
        token: String,
    },
    #[serde(rename = "helper-offer")]
    HelperOffer {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "offer")]
        offer: f64,
        #[serde(rename = "sdp")]
        sdp: String,
    },
    #[serde(rename = "helper-media")]
    HelperMedia {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "offer")]
        offer: f64,
        #[serde(rename = "peer")]
        peer: RTCPeerConnectionState,
        #[serde(rename = "playback")]
        playback: HelperClientMessageHelperMediaPlayback,
        #[serde(rename = "muted")]
        muted: bool,
        #[serde(rename = "seq")]
        seq: i64,
    },
    #[serde(rename = "helper-levels")]
    HelperLevels {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "mic")]
        mic: f64,
        #[serde(rename = "out")]
        out: f64,
    },
    #[serde(rename = "helper-pause")]
    HelperPause {
        #[serde(rename = "runId")]
        run_id: String,
    },
    #[serde(rename = "helper-rt")]
    HelperRt {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "events")]
        events: Vec<CallRtEvent>,
    },
    #[serde(rename = "helper-error")]
    HelperError {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "message")]
        message: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(HelperClientMessage);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum HelperClientMessageHelperMediaPlayback {
    #[serde(rename = "pending")]
    Pending,
    #[serde(rename = "playing")]
    Playing,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum HelperServerMessage {
    #[serde(rename = "helper-ready")]
    HelperReady {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "muted")]
        muted: bool,
        #[serde(rename = "seq")]
        seq: i64,
        #[serde(rename = "meter")]
        meter: bool,
        #[serde(rename = "held")]
        held: bool,
        #[serde(rename = "levelsMs")]
        levels_ms: f64,
    },
    #[serde(rename = "helper-answer")]
    HelperAnswer {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "offer")]
        offer: f64,
        #[serde(rename = "sdp")]
        sdp: String,
    },
    #[serde(rename = "helper-redial")]
    HelperRedial {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "offer")]
        offer: f64,
    },
    #[serde(rename = "helper-control")]
    HelperControl {
        #[serde(rename = "runId")]
        run_id: String,
        #[serde(rename = "muted", skip_serializing_if = "Option::is_none")]
        muted: Option<bool>,
        #[serde(rename = "seq", skip_serializing_if = "Option::is_none")]
        seq: Option<i64>,
        #[serde(rename = "meter", skip_serializing_if = "Option::is_none")]
        meter: Option<bool>,
        #[serde(rename = "held", skip_serializing_if = "Option::is_none")]
        held: Option<bool>,
    },
    #[serde(rename = "helper-stop")]
    HelperStop {
        #[serde(rename = "runId")]
        run_id: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(HelperServerMessage);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Question {
    #[serde(rename = "question")]
    pub question: String,
    #[serde(rename = "header")]
    pub header: String,
    #[serde(rename = "multiSelect")]
    pub multi_select: bool,
    #[serde(rename = "options")]
    pub options: Vec<QuestionOptionsItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct QuestionOptionsItem {
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "description")]
    pub description: String,
    #[serde(rename = "preview", skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct AskReply {
    #[serde(rename = "answers", skip_serializing_if = "Option::is_none")]
    pub answers: Option<BTreeMap<String, String>>,
    #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
    pub mode: Option<Mode>,
    #[serde(rename = "feedback", skip_serializing_if = "Option::is_none")]
    pub feedback: Option<String>,
    #[serde(rename = "always", skip_serializing_if = "Option::is_none")]
    pub always: Option<LiteralBool<true>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReplayPage {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "url")]
    pub url: String,
    #[serde(rename = "width")]
    pub width: f64,
    #[serde(rename = "height")]
    pub height: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReplayInfo {
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "pages")]
    pub pages: Vec<ReplayPage>,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "quiz", skip_serializing_if = "Option::is_none")]
    pub quiz: Option<String>,
    #[serde(rename = "theme", skip_serializing_if = "Option::is_none")]
    pub theme: Option<ReplayInfoTheme>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ReplayInfoTheme {
    #[serde(rename = "auto")]
    Auto,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ReplayPng {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "png")]
    pub png: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum ClientMessage {
    #[serde(rename = "desktop-install-status")]
    DesktopInstallStatus,
    #[serde(rename = "desktop-install-start")]
    DesktopInstallStart,
    #[serde(rename = "desktop-install-dismiss")]
    DesktopInstallDismiss,
    #[serde(rename = "desktop-shell-status")]
    DesktopShellStatus,
    #[serde(rename = "desktop-shell-rebuild")]
    DesktopShellRebuild,
    #[serde(rename = "desktop-shell-check-update")]
    DesktopShellCheckUpdate,
    #[serde(rename = "desktop-shell-install-update")]
    DesktopShellInstallUpdate,
    #[serde(rename = "voice-capabilities")]
    VoiceCapabilities {
        #[serde(rename = "native")]
        native: bool,
    },
    #[serde(rename = "voice-audio-offer")]
    VoiceAudioOffer {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "sdp")]
        sdp: String,
    },
    #[serde(rename = "voice-audio-ready")]
    VoiceAudioReady {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "voice-audio-failed")]
    VoiceAudioFailed {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "error")]
        error: String,
    },
    #[serde(rename = "voice-cancel")]
    VoiceCancel {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "kind")]
        kind: ClientMessageVoiceCancelKind,
    },
    #[serde(rename = "run-watch")]
    RunWatch {
        #[serde(rename = "folder", deserialize_with = "Option::deserialize")]
        folder: Option<String>,
    },
    #[serde(rename = "run-start")]
    RunStart {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-stop")]
    RunStop {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-start-all")]
    RunStartAll {
        #[serde(rename = "folder")]
        folder: String,
    },
    #[serde(rename = "run-log")]
    RunLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id", deserialize_with = "Option::deserialize")]
        id: Option<String>,
    },
    #[serde(rename = "run-full-log")]
    RunFullLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-edit")]
    RunEdit {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "edit")]
        edit: RunEdit,
    },
    #[serde(rename = "run-remove")]
    RunRemove {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-suggestion")]
    RunSuggestion(ClientMessageRunSuggestion),
    #[serde(rename = "run-find")]
    RunFind {
        #[serde(rename = "folder")]
        folder: String,
    },
    #[serde(rename = "run-free-port")]
    RunFreePort {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "pid")]
        pid: f64,
    },
    #[serde(rename = "run-open")]
    RunOpen {
        #[serde(rename = "url")]
        url: String,
    },
    #[serde(rename = "group-open")]
    GroupOpen {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "instruction")]
        instruction: String,
        #[serde(rename = "handoff", skip_serializing_if = "Option::is_none")]
        handoff: Option<String>,
        #[serde(rename = "worktree")]
        worktree: bool,
        #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
    },
    #[serde(rename = "group-message")]
    GroupMessage {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "target")]
        target: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "group-read")]
    GroupRead {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "group-keep")]
    GroupKeep {
        #[serde(rename = "groupId")]
        group_id: String,
    },
    #[serde(rename = "group-delete")]
    GroupDelete {
        #[serde(rename = "groupId")]
        group_id: String,
    },
    #[serde(rename = "hello")]
    Hello {
        #[serde(rename = "sessionId", deserialize_with = "Option::deserialize")]
        session_id: Option<String>,
        #[serde(rename = "afterSeq")]
        after_seq: i64,
        #[serde(rename = "serverId", skip_serializing_if = "Option::is_none")]
        server_id: Option<String>,
        #[serde(rename = "nativeCall", skip_serializing_if = "Option::is_none")]
        native_call: Option<LiteralBool<true>>,
    },
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "peek")]
    Peek {
        #[serde(rename = "ids")]
        ids: Vec<String>,
    },
    #[serde(rename = "send")]
    Send {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "pastes", skip_serializing_if = "Option::is_none")]
        pastes: Option<Vec<String>>,
        #[serde(rename = "files", skip_serializing_if = "Option::is_none")]
        files: Option<Vec<Upload>>,
        #[serde(rename = "thumbs", skip_serializing_if = "Option::is_none")]
        thumbs: Option<Vec<Option<String>>>,
        #[serde(rename = "links", skip_serializing_if = "Option::is_none")]
        links: Option<Vec<TextLink>>,
        #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
        id: Option<String>,
        #[serde(rename = "style", skip_serializing_if = "Option::is_none")]
        style: Option<ReplyStyle>,
        #[serde(rename = "seen", skip_serializing_if = "Option::is_none")]
        seen: Option<StretchSeen>,
    },
    #[serde(rename = "permission-answer")]
    PermissionAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "allow")]
        allow: bool,
        #[serde(rename = "reply", skip_serializing_if = "Option::is_none")]
        reply: Option<AskReply>,
    },
    #[serde(rename = "ui-block-failed")]
    UiBlockFailed {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "index")]
        index: f64,
        #[serde(rename = "blockType")]
        block_type: String,
        #[serde(rename = "why")]
        why: String,
    },
    #[serde(rename = "interrupt")]
    Interrupt {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "resume-turn")]
    ResumeTurn {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "style", skip_serializing_if = "Option::is_none")]
        style: Option<ReplyStyle>,
    },
    #[serde(rename = "force-stop")]
    ForceStop {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "claims-verify")]
    ClaimsVerify {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "agents")]
        agents: Vec<ClaimAgent>,
        #[serde(rename = "claimId", skip_serializing_if = "Option::is_none")]
        claim_id: Option<String>,
    },
    #[serde(rename = "claims-check")]
    ClaimsCheck {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "replyId")]
        reply_id: String,
    },
    #[serde(rename = "reload")]
    Reload {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "style", skip_serializing_if = "Option::is_none")]
        style: Option<ReplyStyle>,
    },
    #[serde(rename = "handoff")]
    Handoff {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "handoff-dismiss")]
    HandoffDismiss {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "remote-control")]
    RemoteControl {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "link-invite")]
    LinkInvite {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "link-close")]
    LinkClose {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "link-join")]
    LinkJoin {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "relay", skip_serializing_if = "Option::is_none")]
        relay: Option<String>,
    },
    #[serde(rename = "link-answer")]
    LinkAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "accept")]
        accept: bool,
        #[serde(rename = "requestId", skip_serializing_if = "Option::is_none")]
        request_id: Option<String>,
    },
    #[serde(rename = "link-note")]
    LinkNote {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "link-forward")]
    LinkForward {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
    },
    #[serde(rename = "link-seen")]
    LinkSeen {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "link-secret")]
    LinkSecret {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "value")]
        value: String,
    },
    #[serde(rename = "link-wake")]
    LinkWake {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "link-agent")]
    LinkAgent {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "mode")]
        mode: LinkAgentMode,
    },
    #[serde(rename = "link-move")]
    LinkMove {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "from")]
        from: String,
    },
    #[serde(rename = "link-forward-all")]
    LinkForwardAll {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemIds", skip_serializing_if = "Option::is_none")]
        item_ids: Option<Vec<String>>,
    },
    #[serde(rename = "link-env")]
    LinkEnv {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "replace", skip_serializing_if = "Option::is_none")]
        replace: Option<LiteralBool<true>>,
    },
    #[serde(rename = "link-reveal")]
    LinkReveal {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
    },
    #[serde(rename = "link-draft")]
    LinkDraft {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "send")]
        send: bool,
    },
    #[serde(rename = "list-past")]
    ListPast {
        #[serde(rename = "fresh", skip_serializing_if = "Option::is_none")]
        fresh: Option<bool>,
    },
    #[serde(rename = "find-dirs")]
    FindDirs {
        #[serde(rename = "query")]
        query: String,
    },
    #[serde(rename = "search")]
    Search {
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "cwd", skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    #[serde(rename = "search-ai")]
    SearchAi {
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "cwd", skip_serializing_if = "Option::is_none")]
        cwd: Option<String>,
    },
    #[serde(rename = "search-ai-stop")]
    SearchAiStop,
    #[serde(rename = "open")]
    Open {
        #[serde(rename = "cwd")]
        cwd: String,
        #[serde(rename = "mode", skip_serializing_if = "Option::is_none")]
        mode: Option<Mode>,
        #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
        #[serde(rename = "speed", skip_serializing_if = "Option::is_none")]
        speed: Option<CodexSpeed>,
        #[serde(rename = "codexAgentSpeed", skip_serializing_if = "Option::is_none")]
        codex_agent_speed: Option<CodexSpeed>,
        #[serde(rename = "advisor", skip_serializing_if = "Option::is_none")]
        advisor: Option<bool>,
    },
    #[serde(rename = "resume")]
    Resume {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "widget", skip_serializing_if = "Option::is_none")]
        widget: Option<LiteralBool<true>>,
    },
    #[serde(rename = "commander-open")]
    CommanderOpen {
        #[serde(rename = "model", skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(rename = "effort", skip_serializing_if = "Option::is_none")]
        effort: Option<Effort>,
        #[serde(rename = "speed", skip_serializing_if = "Option::is_none")]
        speed: Option<CodexSpeed>,
        #[serde(rename = "codexAgentSpeed", skip_serializing_if = "Option::is_none")]
        codex_agent_speed: Option<CodexSpeed>,
    },
    #[serde(rename = "commander-consult")]
    CommanderConsult {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "commander-auto")]
    CommanderAuto {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "commander-power")]
    CommanderPower {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "commander-log-read")]
    CommanderLogRead,
    #[serde(rename = "set-mode")]
    SetMode {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "mode")]
        mode: Mode,
        #[serde(rename = "req", skip_serializing_if = "Option::is_none")]
        req: Option<String>,
    },
    #[serde(rename = "set-mcp")]
    SetMcp {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "keys")]
        keys: Vec<String>,
        #[serde(rename = "servers", skip_serializing_if = "Option::is_none")]
        servers: Option<BTreeMap<String, bool>>,
        #[serde(rename = "keepDefault", skip_serializing_if = "Option::is_none")]
        keep_default: Option<bool>,
    },
    #[serde(rename = "mcp-status")]
    McpStatus {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "set-browser")]
    SetBrowser {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "choice", deserialize_with = "Option::deserialize")]
        choice: Option<BrowserChoice>,
    },
    #[serde(rename = "mcp-auth")]
    McpAuth {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "server")]
        server: String,
    },
    #[serde(rename = "mcp-reconnect")]
    McpReconnect {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "server")]
        server: String,
    },
    #[serde(rename = "set-model")]
    SetModel {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "model")]
        model: String,
        #[serde(rename = "effort")]
        effort: Effort,
        #[serde(rename = "speed", skip_serializing_if = "Option::is_none")]
        speed: Option<CodexSpeed>,
        #[serde(rename = "req", skip_serializing_if = "Option::is_none")]
        req: Option<String>,
    },
    #[serde(rename = "set-advisor")]
    SetAdvisor {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "on")]
        on: bool,
        #[serde(rename = "req", skip_serializing_if = "Option::is_none")]
        req: Option<String>,
    },
    #[serde(rename = "set-speed")]
    SetSpeed {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "speed")]
        speed: CodexSpeed,
        #[serde(rename = "req", skip_serializing_if = "Option::is_none")]
        req: Option<String>,
    },
    #[serde(rename = "set-codex-agent-speed")]
    SetCodexAgentSpeed {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "speed")]
        speed: CodexSpeed,
        #[serde(rename = "req", skip_serializing_if = "Option::is_none")]
        req: Option<String>,
    },
    #[serde(rename = "switch-provider")]
    SwitchProvider {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "model")]
        model: String,
        #[serde(rename = "effort")]
        effort: Effort,
    },
    #[serde(rename = "request-session")]
    RequestSession {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "instruction")]
        instruction: String,
    },
    #[serde(rename = "close")]
    Close {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "rename")]
    Rename {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "title")]
        title: String,
    },
    #[serde(rename = "retitle")]
    Retitle {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "archive")]
    Archive {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "archived")]
        archived: bool,
    },
    #[serde(rename = "delete")]
    Delete {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "worktree", skip_serializing_if = "Option::is_none")]
        worktree: Option<LiteralBool<true>>,
    },
    #[serde(rename = "branch")]
    Branch {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "item")]
        item: String,
        #[serde(rename = "worktree", skip_serializing_if = "Option::is_none")]
        worktree: Option<LiteralBool<true>>,
    },
    #[serde(rename = "continue-in-worktree")]
    ContinueInWorktree {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "viewRoot")]
        view_root: String,
    },
    #[serde(rename = "list-dirs")]
    ListDirs {
        #[serde(rename = "path")]
        path: String,
    },
    #[serde(rename = "stop-task")]
    StopTask {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "taskId")]
        task_id: String,
    },
    #[serde(rename = "agent-message")]
    AgentMessage {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "agentId")]
        agent_id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "watch-log")]
    WatchLog {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "taskId", deserialize_with = "Option::deserialize")]
        task_id: Option<String>,
        #[serde(rename = "source", skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    #[serde(rename = "dismiss")]
    Dismiss {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "map-open")]
    MapOpen {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "round-answer")]
    RoundAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "answers")]
        answers: Vec<RoundPick>,
        #[serde(rename = "extra", skip_serializing_if = "Option::is_none")]
        extra: Option<String>,
    },
    #[serde(rename = "practice-start")]
    PracticeStart {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "topic")]
        topic: String,
        #[serde(rename = "title")]
        title: String,
        #[serde(rename = "questions")]
        questions: f64,
        #[serde(rename = "check")]
        check: bool,
    },
    #[serde(rename = "practice-answer")]
    PracticeAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "option")]
        option: f64,
    },
    #[serde(rename = "practice-hint")]
    PracticeHint {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
    },
    #[serde(rename = "practice-skip")]
    PracticeSkip {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
    },
    #[serde(rename = "practice-report")]
    PracticeReport {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
    },
    #[serde(rename = "practice-reason")]
    PracticeReason {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "itemId")]
        item_id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "practice-next")]
    PracticeNext {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
    },
    #[serde(rename = "practice-end")]
    PracticeEnd {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
    },
    #[serde(rename = "practice-save")]
    PracticeSave {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "blockId")]
        block_id: String,
        #[serde(rename = "save")]
        save: bool,
    },
    #[serde(rename = "proto-answer")]
    ProtoAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "values")]
        values: BTreeMap<String, Value>,
        #[serde(rename = "note")]
        note: String,
        #[serde(
            rename = "variant",
            skip_serializing_if = "Option::is_none",
            default,
            deserialize_with = "super::optional_nullable"
        )]
        variant: Option<Option<String>>,
        #[serde(rename = "comments", skip_serializing_if = "Option::is_none")]
        comments: Option<Vec<ProtoComment>>,
    },
    #[serde(rename = "checklist-answer")]
    ChecklistAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "ticked")]
        ticked: Vec<f64>,
        #[serde(rename = "note")]
        note: String,
    },
    #[serde(rename = "visual-mode-answer")]
    VisualModeAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "where")]
        r#where: VisualWhere,
        #[serde(rename = "remember")]
        remember: bool,
        #[serde(rename = "figure", skip_serializing_if = "Option::is_none")]
        figure: Option<bool>,
        #[serde(rename = "skipped", skip_serializing_if = "Option::is_none")]
        skipped: Option<LiteralBool<true>>,
    },
    #[serde(rename = "upload-answer")]
    UploadAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "files", skip_serializing_if = "Option::is_none")]
        files: Option<Vec<Upload>>,
    },
    #[serde(rename = "retry-unsent")]
    RetryUnsent {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "unqueue")]
    Unqueue {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "then")]
        then: ClientMessageUnqueueThen,
    },
    #[serde(rename = "replay-load")]
    ReplayLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "image-stop")]
    ImageStop {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "changes-load")]
    ChangesLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "path")]
        path: String,
    },
    #[serde(rename = "changes-revert")]
    ChangesRevert {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "hunk", skip_serializing_if = "Option::is_none")]
        hunk: Option<f64>,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "changes-undo")]
    ChangesUndo {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "undo")]
        undo: String,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "changes-index")]
    ChangesIndex {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "changes-context")]
    ChangesContext {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "from")]
        from: f64,
        #[serde(rename = "count")]
        count: f64,
    },
    #[serde(rename = "agent-load")]
    AgentLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "tool-output-load")]
    ToolOutputLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "context-load")]
    ContextLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "category")]
        category: String,
    },
    #[serde(rename = "agent-activity")]
    AgentActivity {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "since")]
        since: Vec<(String, f64)>,
    },
    #[serde(rename = "watch-load")]
    WatchLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "before", skip_serializing_if = "Option::is_none")]
        before: Option<i64>,
    },
    #[serde(rename = "watch-subs")]
    WatchSubs {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "since")]
        since: Vec<(String, f64)>,
    },
    #[serde(rename = "history-load")]
    HistoryLoad {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "before")]
        before: i64,
        #[serde(rename = "until", skip_serializing_if = "Option::is_none")]
        until: Option<f64>,
        #[serde(rename = "id", skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    #[serde(rename = "history-find")]
    HistoryFind {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "query")]
        query: String,
    },
    #[serde(rename = "warm")]
    Warm {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "style", skip_serializing_if = "Option::is_none")]
        style: Option<ReplyStyle>,
        #[serde(rename = "spare", skip_serializing_if = "Option::is_none")]
        spare: Option<bool>,
    },
    #[serde(rename = "tree-list")]
    TreeList {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "path")]
        path: String,
    },
    #[serde(rename = "tree-read")]
    TreeRead {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "path")]
        path: String,
    },
    #[serde(rename = "tree-find")]
    TreeFind {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "viewRoot", skip_serializing_if = "Option::is_none")]
        view_root: Option<String>,
        #[serde(rename = "query")]
        query: String,
    },
    #[serde(rename = "mention-find")]
    MentionFind {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "query")]
        query: String,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "mention-list")]
    MentionList {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "path")]
        path: String,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "voice-set")]
    VoiceSet {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "stt-warm")]
    SttWarm,
    #[serde(rename = "stt-start")]
    SttStart {
        #[serde(rename = "take")]
        take: f64,
    },
    #[serde(rename = "stt-stop")]
    SttStop {
        #[serde(rename = "take")]
        take: f64,
    },
    #[serde(rename = "stt-cancel")]
    SttCancel {
        #[serde(rename = "take")]
        take: f64,
    },
    #[serde(rename = "client-diag")]
    ClientDiag {
        #[serde(rename = "scope")]
        scope: ClientMessageClientDiagScope,
        #[serde(rename = "events")]
        events: Vec<BTreeMap<String, Option<ClientMessageClientDiagEventsItemValue>>>,
    },
    #[serde(rename = "call-start")]
    CallStart {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "sdp")]
        sdp: String,
        #[serde(rename = "offer")]
        offer: f64,
    },
    #[serde(rename = "call-helper-start")]
    CallHelperStart {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "callId")]
        call_id: String,
    },
    #[serde(rename = "call-mute")]
    CallMute {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "muted")]
        muted: bool,
        #[serde(rename = "seq")]
        seq: i64,
    },
    #[serde(rename = "call-meter")]
    CallMeter {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "call-stop")]
    CallStop {
        #[serde(rename = "callId")]
        call_id: String,
    },
    #[serde(rename = "call-report")]
    CallReport {
        #[serde(rename = "callId")]
        call_id: String,
    },
    #[serde(rename = "call-dismiss")]
    CallDismiss {
        #[serde(rename = "callId")]
        call_id: String,
    },
    #[serde(rename = "call-pause")]
    CallPause {
        #[serde(rename = "callId")]
        call_id: String,
    },
    #[serde(rename = "call-warm")]
    CallWarm {
        #[serde(rename = "sessionId")]
        session_id: String,
    },
    #[serde(rename = "call-rt")]
    CallRt {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "events")]
        events: Vec<CallRtEvent>,
    },
    #[serde(rename = "call-undo")]
    CallUndo {
        #[serde(rename = "callId")]
        call_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "voice-recap")]
    VoiceRecap {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "reply")]
        reply: String,
        #[serde(rename = "prompt")]
        prompt: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "voice-preview")]
    VoicePreview {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "voice", deserialize_with = "Option::deserialize")]
        voice: Option<CallVoice>,
    },
    #[serde(rename = "voice-preview-cancel")]
    VoicePreviewCancel {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "replay-voice")]
    ReplayVoice {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "voice-line")]
    VoiceLine {
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "glitch")]
        glitch: bool,
    },
    #[serde(rename = "bubble-mode")]
    BubbleMode,
    #[serde(rename = "app-mode")]
    AppMode,
    #[serde(rename = "quit-check")]
    QuitCheck,
    #[serde(rename = "quit")]
    Quit,
    #[serde(rename = "connect-check")]
    ConnectCheck,
    #[serde(rename = "login-start")]
    LoginStart,
    #[serde(rename = "login-cancel")]
    LoginCancel,
    #[serde(rename = "logout")]
    Logout,
    #[serde(rename = "login-code")]
    LoginCode {
        #[serde(rename = "code")]
        code: String,
    },
    #[serde(rename = "claude-accounts-list")]
    ClaudeAccountsList,
    #[serde(rename = "claude-account-create")]
    ClaudeAccountCreate {
        #[serde(rename = "name")]
        name: String,
        #[serde(rename = "folders")]
        folders: Vec<String>,
    },
    #[serde(rename = "claude-account-edit")]
    ClaudeAccountEdit {
        #[serde(rename = "accountId")]
        account_id: String,
        #[serde(rename = "patch")]
        patch: ClaudeAccountPatch,
    },
    #[serde(rename = "claude-account-remove")]
    ClaudeAccountRemove {
        #[serde(rename = "accountId")]
        account_id: String,
    },
    #[serde(rename = "claude-account-login-start")]
    ClaudeAccountLoginStart {
        #[serde(rename = "accountId")]
        account_id: String,
    },
    #[serde(rename = "claude-account-login-cancel")]
    ClaudeAccountLoginCancel {
        #[serde(rename = "accountId")]
        account_id: String,
    },
    #[serde(rename = "claude-account-logout")]
    ClaudeAccountLogout {
        #[serde(rename = "accountId")]
        account_id: String,
    },
    #[serde(rename = "claude-account-login-code")]
    ClaudeAccountLoginCode {
        #[serde(rename = "accountId")]
        account_id: String,
        #[serde(rename = "code")]
        code: String,
    },
    #[serde(rename = "codex-check")]
    CodexCheck,
    #[serde(rename = "codex-login-cancel")]
    CodexLoginCancel,
    #[serde(rename = "codex-logout")]
    CodexLogout,
    #[serde(rename = "codex-models")]
    CodexModels,
    #[serde(rename = "codex-agent-fast")]
    CodexAgentFast {
        #[serde(rename = "sessionId", deserialize_with = "Option::deserialize")]
        session_id: Option<String>,
    },
    #[serde(rename = "claude-models")]
    ClaudeModels,
    #[serde(rename = "opencode-check")]
    OpencodeCheck,
    #[serde(rename = "opencode-models")]
    OpencodeModels,
    #[serde(rename = "codex-login-start")]
    CodexLoginStart {
        #[serde(rename = "flow")]
        flow: CodexLoginFlow,
    },
    #[serde(rename = "settings-load")]
    SettingsLoad,
    #[serde(rename = "call-voices-load")]
    CallVoicesLoad,
    #[serde(rename = "settings-set")]
    SettingsSet {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "patch")]
        patch: SettingsPatch,
    },
    #[serde(rename = "open-surface")]
    OpenSurface {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "mode")]
        mode: OpenMode,
        #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
    #[serde(rename = "engine-switch")]
    EngineSwitch {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "mode")]
        mode: OpenMode,
        #[serde(rename = "path", skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[serde(rename = "askEngine", skip_serializing_if = "Option::is_none")]
        ask_engine: Option<bool>,
    },
    #[serde(rename = "engine-ready")]
    EngineReady {
        #[serde(rename = "gen")]
        r#gen: f64,
    },
    #[serde(rename = "terminal-answer")]
    TerminalAnswer {
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "allow")]
        allow: bool,
        #[serde(rename = "always", skip_serializing_if = "Option::is_none")]
        always: Option<LiteralBool<true>>,
    },
    #[serde(rename = "terminal-hooks-load")]
    TerminalHooksLoad,
    #[serde(rename = "terminal-hooks-preview")]
    TerminalHooksPreview {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "terminal-hooks-set")]
    TerminalHooksSet {
        #[serde(rename = "on")]
        on: bool,
        #[serde(rename = "base")]
        base: String,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "folder-menu-load")]
    FolderMenuLoad,
    #[serde(rename = "folder-menu-set")]
    FolderMenuSet {
        #[serde(rename = "on")]
        on: bool,
        #[serde(rename = "req")]
        req: String,
    },
    #[serde(rename = "seen")]
    Seen,
    #[serde(rename = "raise")]
    Raise {
        #[serde(rename = "title")]
        title: String,
    },
    #[serde(rename = "open-url")]
    OpenUrl {
        #[serde(rename = "url")]
        url: String,
    },
    #[serde(rename = "open-html")]
    OpenHtml {
        #[serde(rename = "html")]
        html: String,
        #[serde(rename = "title")]
        title: String,
    },
    #[serde(rename = "dev-urls")]
    DevUrls {
        #[serde(rename = "cwd")]
        cwd: String,
    },
    #[serde(rename = "explain")]
    Explain {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "thread")]
        thread: String,
        #[serde(rename = "excerpt")]
        excerpt: String,
        #[serde(rename = "turns")]
        turns: Vec<ExplainTurn>,
        #[serde(rename = "question")]
        question: String,
        #[serde(rename = "deep", skip_serializing_if = "Option::is_none")]
        deep: Option<bool>,
    },
    #[serde(rename = "ui-press")]
    UiPress {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "plugin")]
        plugin: String,
        #[serde(rename = "key", deserialize_with = "Option::deserialize")]
        key: Option<String>,
        #[serde(rename = "path")]
        path: Vec<f64>,
        #[serde(rename = "href", skip_serializing_if = "Option::is_none")]
        href: Option<String>,
    },
    #[serde(rename = "ui-prompt-answer")]
    UiPromptAnswer {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "answer")]
        answer: UiPromptAnswer,
    },
    #[serde(rename = "skills-load")]
    SkillsLoad {
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "skills-suggest")]
    SkillsSuggest {
        #[serde(rename = "sessionId")]
        session_id: String,
        #[serde(rename = "draft")]
        draft: String,
        #[serde(rename = "deep", skip_serializing_if = "Option::is_none")]
        deep: Option<SkillDeep>,
    },
    #[serde(rename = "skills-suggest-stop")]
    SkillsSuggestStop,
    #[serde(rename = "skills-forget")]
    SkillsForget {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "skills-organize")]
    SkillsOrganize {
        #[serde(rename = "sessionId", skip_serializing_if = "Option::is_none")]
        session_id: Option<String>,
    },
    #[serde(rename = "skills-organize-stop")]
    SkillsOrganizeStop,
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(ClientMessage);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClientMessageVoiceCancelKind {
    #[serde(rename = "recap")]
    Recap,
    #[serde(rename = "replay")]
    Replay,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ClientMessageRunSuggestion {
    Case1 {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "accept")]
        accept: LiteralBool<false>,
    },
    Case2 {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "accept")]
        accept: LiteralBool<true>,
        #[serde(rename = "command")]
        command: String,
        #[serde(rename = "cwd")]
        cwd: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClientMessageUnqueueThen {
    #[serde(rename = "remove")]
    Remove,
    #[serde(rename = "now")]
    Now,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum ClientMessageClientDiagScope {
    #[serde(rename = "dictation")]
    Dictation,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ClientMessageClientDiagEventsItemValue {
    Case1(String),
    Case2(f64),
    Case3(bool),
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserStatus {
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "live")]
    Live,
    #[serde(rename = "error")]
    Error,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserTab {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "title")]
    pub title: String,
    #[serde(rename = "url")]
    pub url: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
pub enum BrowserTool {
    #[serde(rename = "claude")]
    Claude,
    #[serde(rename = "playwright")]
    Playwright,
    #[serde(rename = "devtools")]
    Devtools,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserState {
    #[serde(rename = "status")]
    pub status: BrowserStatus,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "engine", deserialize_with = "Option::deserialize")]
    pub engine: Option<String>,
    #[serde(rename = "port", deserialize_with = "Option::deserialize")]
    pub port: Option<f64>,
    #[serde(rename = "held")]
    pub held: bool,
    #[serde(rename = "agents")]
    pub agents: bool,
    #[serde(rename = "tabs")]
    pub tabs: Vec<BrowserTab>,
    #[serde(rename = "active", deserialize_with = "Option::deserialize")]
    pub active: Option<String>,
    #[serde(rename = "canBack")]
    pub can_back: bool,
    #[serde(rename = "canForward")]
    pub can_forward: bool,
    #[serde(rename = "loading")]
    pub loading: bool,
    #[serde(rename = "tools")]
    pub tools: Vec<BrowserTool>,
    #[serde(rename = "unavailable")]
    pub unavailable: BTreeMap<BrowserTool, String>,
    #[serde(rename = "rec", deserialize_with = "Option::deserialize")]
    pub rec: Option<BrowserStateRec>,
    #[serde(rename = "saved", deserialize_with = "Option::deserialize")]
    pub saved: Option<BrowserVideo>,
    #[serde(rename = "recWhy", deserialize_with = "Option::deserialize")]
    pub rec_why: Option<String>,
    #[serde(rename = "recError", deserialize_with = "Option::deserialize")]
    pub rec_error: Option<String>,
    #[serde(rename = "claude", deserialize_with = "Option::deserialize")]
    pub claude: Option<BrowserClaudeSetup>,
    #[serde(rename = "setupWindow")]
    pub setup_window: bool,
    #[serde(rename = "setupError", deserialize_with = "Option::deserialize")]
    pub setup_error: Option<String>,
    #[serde(rename = "driving")]
    pub driving: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserStateRec {
    #[serde(rename = "since")]
    pub since: f64,
    #[serde(rename = "title", deserialize_with = "Option::deserialize")]
    pub title: Option<String>,
    #[serde(rename = "saving", skip_serializing_if = "Option::is_none")]
    pub saving: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserClaudeSetup {
    #[serde(rename = "extension")]
    pub extension: bool,
    #[serde(rename = "host")]
    pub host: bool,
    #[serde(rename = "signedIn")]
    pub signed_in: bool,
    #[serde(rename = "flatpak")]
    pub flatpak: bool,
    #[serde(rename = "desktop")]
    pub desktop: bool,
    #[serde(rename = "checked")]
    pub checked: f64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserVideo {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "src")]
    pub src: String,
    #[serde(rename = "poster", deserialize_with = "Option::deserialize")]
    pub poster: Option<String>,
    #[serde(rename = "ms")]
    pub ms: f64,
    #[serde(rename = "w")]
    pub w: f64,
    #[serde(rename = "h")]
    pub h: f64,
    #[serde(rename = "bytes", skip_serializing_if = "Option::is_none")]
    pub bytes: Option<f64>,
    #[serde(
        rename = "title",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub title: Option<Option<String>>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserRecording {
    #[serde(rename = "path")]
    pub path: String,
    #[serde(rename = "src")]
    pub src: String,
    #[serde(rename = "poster", deserialize_with = "Option::deserialize")]
    pub poster: Option<String>,
    #[serde(rename = "ms")]
    pub ms: f64,
    #[serde(rename = "w")]
    pub w: f64,
    #[serde(rename = "h")]
    pub h: f64,
    #[serde(rename = "bytes", skip_serializing_if = "Option::is_none")]
    pub bytes: Option<f64>,
    #[serde(
        rename = "title",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub title: Option<Option<String>>,
    #[serde(rename = "at")]
    pub at: f64,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserWhy {
    #[serde(rename = "panel")]
    Panel,
    #[serde(rename = "session")]
    Session,
    #[serde(rename = "recording")]
    Recording,
    #[serde(rename = "idle")]
    Idle,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum CursorShape {
    #[serde(rename = "arrow")]
    Arrow,
    #[serde(rename = "hand")]
    Hand,
    #[serde(rename = "text")]
    Text,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct BrowserFeedback {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "src")]
    pub src: String,
    #[serde(rename = "text")]
    pub text: String,
    #[serde(rename = "name")]
    pub name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum BrowserServerMessage {
    #[serde(rename = "feedback")]
    Feedback {
        #[serde(rename = "item", skip_serializing_if = "Option::is_none")]
        item: Option<BrowserFeedback>,
        #[serde(rename = "error", skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    #[serde(rename = "state")]
    State {
        #[serde(rename = "state")]
        state: BrowserState,
    },
    #[serde(rename = "meta")]
    Meta {
        #[serde(rename = "w")]
        w: f64,
        #[serde(rename = "h")]
        h: f64,
    },
    #[serde(rename = "cursor")]
    Cursor {
        #[serde(rename = "kind")]
        kind: BrowserServerMessageCursorKind,
        #[serde(rename = "x")]
        x: f64,
        #[serde(rename = "y")]
        y: f64,
        #[serde(rename = "shape")]
        shape: CursorShape,
    },
    #[serde(rename = "recordings")]
    Recordings {
        #[serde(rename = "list")]
        list: Vec<BrowserRecording>,
    },
    #[serde(rename = "activity")]
    Activity {
        #[serde(rename = "tool")]
        tool: BrowserTool,
        #[serde(rename = "session")]
        session: String,
        #[serde(rename = "turn")]
        turn: f64,
    },
    #[serde(rename = "show")]
    Show {
        #[serde(rename = "session")]
        session: String,
    },
    #[serde(rename = "run")]
    Run {
        #[serde(rename = "status")]
        status: BrowserStatus,
        #[serde(rename = "why", deserialize_with = "Option::deserialize")]
        why: Option<BrowserWhy>,
        #[serde(rename = "agents")]
        agents: bool,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(BrowserServerMessage);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserServerMessageCursorKind {
    #[serde(rename = "move")]
    Move,
    #[serde(rename = "down")]
    Down,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserButton {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "left")]
    Left,
    #[serde(rename = "middle")]
    Middle,
    #[serde(rename = "right")]
    Right,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum BrowserClientMessage {
    #[serde(rename = "feedback")]
    Feedback {
        #[serde(rename = "action")]
        action: BrowserClientMessageFeedbackAction,
        #[serde(rename = "x", skip_serializing_if = "Option::is_none")]
        x: Option<f64>,
        #[serde(rename = "y", skip_serializing_if = "Option::is_none")]
        y: Option<f64>,
    },
    #[serde(rename = "view")]
    View {
        #[serde(rename = "open")]
        open: bool,
        #[serde(rename = "visible")]
        visible: bool,
        #[serde(rename = "w")]
        w: f64,
        #[serde(rename = "h")]
        h: f64,
        #[serde(rename = "dpr", skip_serializing_if = "Option::is_none")]
        dpr: Option<f64>,
        #[serde(rename = "sw", skip_serializing_if = "Option::is_none")]
        sw: Option<f64>,
        #[serde(rename = "sh", skip_serializing_if = "Option::is_none")]
        sh: Option<f64>,
    },
    #[serde(rename = "start")]
    Start,
    #[serde(rename = "stop")]
    Stop,
    #[serde(rename = "back")]
    Back,
    #[serde(rename = "forward")]
    Forward,
    #[serde(rename = "reload")]
    Reload,
    #[serde(rename = "tab-new")]
    TabNew,
    #[serde(rename = "navigate")]
    Navigate {
        #[serde(rename = "url")]
        url: String,
    },
    #[serde(rename = "tab-open")]
    TabOpen {
        #[serde(rename = "url")]
        url: String,
    },
    #[serde(rename = "claude-check")]
    ClaudeCheck,
    #[serde(rename = "setup-window")]
    SetupWindow {
        #[serde(rename = "open")]
        open: bool,
    },
    #[serde(rename = "agents")]
    Agents {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "record")]
    Record {
        #[serde(rename = "on")]
        on: bool,
    },
    #[serde(rename = "record-delete")]
    RecordDelete {
        #[serde(rename = "path")]
        path: String,
    },
    #[serde(rename = "record-list")]
    RecordList,
    #[serde(rename = "record-clear")]
    RecordClear,
    #[serde(rename = "tab-select")]
    TabSelect {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "tab-close")]
    TabClose {
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "mouse")]
    Mouse {
        #[serde(rename = "kind")]
        kind: BrowserClientMessageMouseKind,
        #[serde(rename = "x")]
        x: f64,
        #[serde(rename = "y")]
        y: f64,
        #[serde(rename = "button")]
        button: BrowserButton,
        #[serde(rename = "buttons")]
        buttons: f64,
        #[serde(rename = "clicks")]
        clicks: f64,
        #[serde(rename = "mods")]
        mods: f64,
        #[serde(rename = "dx")]
        dx: f64,
        #[serde(rename = "dy")]
        dy: f64,
    },
    #[serde(rename = "key")]
    Key {
        #[serde(rename = "kind")]
        kind: BrowserClientMessageKeyKind,
        #[serde(rename = "key")]
        key: String,
        #[serde(rename = "code")]
        code: String,
        #[serde(rename = "keyCode")]
        key_code: f64,
        #[serde(rename = "text")]
        text: String,
        #[serde(rename = "mods")]
        mods: f64,
        #[serde(rename = "location")]
        location: f64,
        #[serde(rename = "repeat")]
        repeat: bool,
    },
    #[serde(rename = "text")]
    Text {
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(BrowserClientMessage);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserClientMessageFeedbackAction {
    #[serde(rename = "hover")]
    Hover,
    #[serde(rename = "pick")]
    Pick,
    #[serde(rename = "screenshot")]
    Screenshot,
    #[serde(rename = "off")]
    Off,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserClientMessageMouseKind {
    #[serde(rename = "move")]
    Move,
    #[serde(rename = "down")]
    Down,
    #[serde(rename = "up")]
    Up,
    #[serde(rename = "wheel")]
    Wheel,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum BrowserClientMessageKeyKind {
    #[serde(rename = "down")]
    Down,
    #[serde(rename = "up")]
    Up,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RunKind {
    #[serde(rename = "service")]
    Service,
    #[serde(rename = "prod")]
    Prod,
    #[serde(rename = "action")]
    Action,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RunSource {
    #[serde(rename = "package.json")]
    PackageJson,
    #[serde(rename = "workspace")]
    Workspace,
    #[serde(rename = "Makefile")]
    Makefile,
    #[serde(rename = "justfile")]
    Justfile,
    #[serde(rename = "compose")]
    Compose,
    #[serde(rename = "Procfile")]
    Procfile,
    #[serde(rename = "Cargo")]
    Cargo,
    #[serde(rename = "app-qa")]
    AppQa,
    #[serde(rename = "agent")]
    Agent,
    #[serde(rename = "repeat")]
    Repeat,
    #[serde(rename = "finder")]
    Finder,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunCommand {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "kind")]
    pub kind: RunKind,
    #[serde(rename = "destructive")]
    pub destructive: bool,
    #[serde(rename = "source")]
    pub source: RunSource,
    #[serde(rename = "build", skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(rename = "port", skip_serializing_if = "Option::is_none")]
    pub port: Option<f64>,
    #[serde(rename = "web", skip_serializing_if = "Option::is_none")]
    pub web: Option<bool>,
    #[serde(rename = "hidden", skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(rename = "pinned", skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunSuggestion {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "label")]
    pub label: String,
    #[serde(rename = "command")]
    pub command: String,
    #[serde(rename = "cwd")]
    pub cwd: String,
    #[serde(rename = "kind")]
    pub kind: RunKind,
    #[serde(rename = "destructive")]
    pub destructive: bool,
    #[serde(rename = "source")]
    pub source: RunSource,
    #[serde(rename = "build", skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(rename = "port", skip_serializing_if = "Option::is_none")]
    pub port: Option<f64>,
    #[serde(rename = "web", skip_serializing_if = "Option::is_none")]
    pub web: Option<bool>,
    #[serde(rename = "hidden", skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(rename = "pinned", skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
    #[serde(rename = "why")]
    pub why: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum RunPhase {
    #[serde(rename = "starting")]
    Starting,
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "done")]
    Done,
    #[serde(rename = "failed")]
    Failed,
    #[serde(rename = "stopped")]
    Stopped,
    #[serde(rename = "blocked")]
    Blocked,
    #[serde(untagged)]
    Unknown(String),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunHolder {
    #[serde(rename = "pid")]
    pub pid: f64,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "port")]
    pub port: f64,
    #[serde(rename = "stoppable")]
    pub stoppable: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunState {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "phase")]
    pub phase: RunPhase,
    #[serde(rename = "startedAt")]
    pub started_at: f64,
    #[serde(rename = "endedAt", skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<f64>,
    #[serde(
        rename = "exit",
        skip_serializing_if = "Option::is_none",
        default,
        deserialize_with = "super::optional_nullable"
    )]
    pub exit: Option<Option<f64>>,
    #[serde(rename = "step", skip_serializing_if = "Option::is_none")]
    pub step: Option<(f64, f64)>,
    #[serde(rename = "ports")]
    pub ports: Vec<f64>,
    #[serde(rename = "mb", deserialize_with = "Option::deserialize")]
    pub mb: Option<f64>,
    #[serde(rename = "holder", skip_serializing_if = "Option::is_none")]
    pub holder: Option<RunHolder>,
    #[serde(rename = "errors", skip_serializing_if = "Option::is_none")]
    pub errors: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunFolder {
    #[serde(rename = "folder")]
    pub folder: String,
    #[serde(rename = "pm", deserialize_with = "Option::deserialize")]
    pub pm: Option<String>,
    #[serde(rename = "sources")]
    pub sources: Vec<String>,
    #[serde(rename = "commands")]
    pub commands: Vec<RunCommand>,
    #[serde(rename = "suggestions")]
    pub suggestions: Vec<RunSuggestion>,
    #[serde(rename = "runs")]
    pub runs: Vec<RunState>,
    #[serde(rename = "elsewhere")]
    pub elsewhere: f64,
    #[serde(rename = "finding")]
    pub finding: bool,
    #[serde(rename = "findError", skip_serializing_if = "Option::is_none")]
    pub find_error: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunEdit {
    #[serde(rename = "label", skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(rename = "hidden", skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
    #[serde(rename = "pinned", skip_serializing_if = "Option::is_none")]
    pub pinned: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum RunClientMessage {
    #[serde(rename = "run-watch")]
    RunWatch {
        #[serde(rename = "folder", deserialize_with = "Option::deserialize")]
        folder: Option<String>,
    },
    #[serde(rename = "run-start")]
    RunStart {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-stop")]
    RunStop {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-start-all")]
    RunStartAll {
        #[serde(rename = "folder")]
        folder: String,
    },
    #[serde(rename = "run-log")]
    RunLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id", deserialize_with = "Option::deserialize")]
        id: Option<String>,
    },
    #[serde(rename = "run-full-log")]
    RunFullLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-edit")]
    RunEdit {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "edit")]
        edit: RunEdit,
    },
    #[serde(rename = "run-remove")]
    RunRemove {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
    },
    #[serde(rename = "run-suggestion")]
    RunSuggestion(RunClientMessageRunSuggestion),
    #[serde(rename = "run-find")]
    RunFind {
        #[serde(rename = "folder")]
        folder: String,
    },
    #[serde(rename = "run-free-port")]
    RunFreePort {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "pid")]
        pid: f64,
    },
    #[serde(rename = "run-open")]
    RunOpen {
        #[serde(rename = "url")]
        url: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(RunClientMessage);

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum RunClientMessageRunSuggestion {
    Case1 {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "accept")]
        accept: LiteralBool<false>,
    },
    Case2 {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "accept")]
        accept: LiteralBool<true>,
        #[serde(rename = "command")]
        command: String,
        #[serde(rename = "cwd")]
        cwd: String,
    },
    Unknown(Value),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(remote = "Self", tag = "type")]
pub enum RunServerMessage {
    #[serde(rename = "run-folder")]
    RunFolder {
        #[serde(rename = "folder")]
        folder: RunFolder,
    },
    #[serde(rename = "run-stats")]
    RunStats {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "stats")]
        stats: Vec<RunServerMessageRunStatsStatsItem>,
    },
    #[serde(rename = "run-log")]
    RunLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(rename = "run-full-log")]
    RunFullLog {
        #[serde(rename = "folder")]
        folder: String,
        #[serde(rename = "id")]
        id: String,
        #[serde(rename = "text")]
        text: String,
    },
    #[serde(untagged)]
    Unknown(Value),
}
wire_enum!(RunServerMessage);

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RunServerMessageRunStatsStatsItem {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "ports")]
    pub ports: Vec<f64>,
    #[serde(rename = "mb", deserialize_with = "Option::deserialize")]
    pub mb: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OpencodeModel {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "providerID")]
    pub provider_id: String,
    #[serde(rename = "modelID")]
    pub model_id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "providerName")]
    pub provider_name: String,
    #[serde(rename = "efforts")]
    pub efforts: Vec<String>,
    #[serde(rename = "defaultEffort", deserialize_with = "Option::deserialize")]
    pub default_effort: Option<String>,
    #[serde(rename = "contextWindow", deserialize_with = "Option::deserialize")]
    pub context_window: Option<f64>,
    #[serde(rename = "images")]
    pub images: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OpencodeIntegration {
    #[serde(rename = "id")]
    pub id: String,
    #[serde(rename = "name")]
    pub name: String,
    #[serde(rename = "connected")]
    pub connected: bool,
    #[serde(rename = "needsAuth", deserialize_with = "Option::deserialize")]
    pub needs_auth: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct OpencodeStatus {
    #[serde(rename = "installed")]
    pub installed: bool,
    #[serde(rename = "version", deserialize_with = "Option::deserialize")]
    pub version: Option<String>,
    #[serde(rename = "versionOk")]
    pub version_ok: bool,
    #[serde(rename = "connected")]
    pub connected: bool,
    #[serde(rename = "integrations")]
    pub integrations: Vec<OpencodeIntegration>,
    #[serde(rename = "models")]
    pub models: f64,
    #[serde(rename = "error", deserialize_with = "Option::deserialize")]
    pub error: Option<String>,
    #[serde(rename = "checkedAt")]
    pub checked_at: f64,
}
