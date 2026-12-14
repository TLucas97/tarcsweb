use super::{AgentState, Attachment, ChecklistSpec, PinnedAsk, Question, RoundSpec};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Pair {
    Controller {
        controls: Vec<String>,
        #[serde(default)]
        autopilot: Option<bool>,
    },
    Target { by: String },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairRow {
    pub id: String,
    pub queued: usize,
    pub asks: Vec<PinnedAsk>,
    pub agents: Vec<PairAgent>,
    pub more: usize,
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub auto: bool,
    #[serde(default)]
    pub now: Option<String>,
    #[serde(default)]
    pub since: Option<f64>,
    #[serde(default)]
    pub questions: Option<Vec<PairQuestion>>,
    #[serde(default)]
    pub result: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairQuestion {
    pub id: String,
    pub tool: String,
    pub title: String,
    pub at: f64,
    #[serde(default)]
    pub detail: Option<PairQuestionDetail>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum PairQuestionDetail {
    Round { round: RoundSpec },
    Checklist { checklist: ChecklistSpec },
    Question { questions: Vec<Question> },
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairAgent {
    pub id: String,
    pub name: String,
    pub state: AgentState,
    pub now: String,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DraftState {
    Pending,
    Sent,
    Queued,
    Held,
    Discarded,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairDraft {
    pub id: String,
    pub target: String,
    pub name: String,
    pub account: Option<String>,
    pub text: String,
    #[serde(default)]
    pub files: Vec<Attachment>,
    pub state: DraftState,
    pub error: Option<String>,
    #[serde(default)]
    pub brief: Option<PairBrief>,
    /// Sending it opens a new paired session; the text is its handoff and target stays "" until then.
    #[serde(default)]
    pub open: Option<PairOpen>,
    #[serde(default)]
    pub auto: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairOpen {
    pub folder: String,
    pub model: String,
    pub effort: String,
    pub worktree: bool,
    pub instruction: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairOpenOptions {
    pub folder: String,
    pub model: String,
    pub effort: String,
    pub worktree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairBrief {
    pub points: Vec<String>,
    pub skills: Vec<PairSkill>,
    pub search: String,
    pub added: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairSkill {
    pub name: String,
    pub why: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PairResult {
    pub id: String,
    pub target: String,
    pub name: String,
    pub ok: bool,
    pub text: String,
    #[serde(default)]
    pub summary: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenAccount {
    Main,
}
