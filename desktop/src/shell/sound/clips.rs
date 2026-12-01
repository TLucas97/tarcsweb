use rand::random_range;

macro_rules! clip {
    ($file:expr) => {
        Clip {
            label: $file,
            bytes: include_bytes!(concat!("../../../../web/public/sounds/", $file, ".mp3")),
        }
    };
}

macro_rules! bank {
    ($name:literal; $($index:literal),+) => {
        &[$(clip!(concat!($name, "-", stringify!($index)))),+]
    };
    ($name:literal, glitch; $($index:literal),+) => {
        &[$(clip!(concat!($name, "-", stringify!($index), "-g"))),+]
    };
}

#[derive(Clone, Copy)]
pub(super) struct Clip {
    pub label: &'static str,
    pub bytes: &'static [u8],
}

pub(super) const SENT: Clip = clip!("sent");
pub(super) const NEEDS: Clip = clip!("needs-you");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Sub,
    Codex,
    Job,
    Turn,
    Tab,
    All,
    Perm,
    Question,
    Error,
    Elsewhere,
    Subs,
    Codexes,
    Jobs,
    Tasks,
    Tabs,
}

impl Line {
    pub fn clip(self, glitch: bool, count: Option<usize>) -> Clip {
        let clips: &[Clip] = match (self, glitch) {
            (Self::Sub, false) => bank!("sub"; 1, 2, 3, 4, 5),
            (Self::Sub, true) => bank!("sub", glitch; 1, 2, 3, 4, 5),
            (Self::Codex, false) => bank!("codex"; 1, 2, 3, 4, 5),
            (Self::Codex, true) => bank!("codex", glitch; 1, 2, 3, 4, 5),
            (Self::Job, false) => bank!("job"; 1, 2, 3, 4, 5),
            (Self::Job, true) => bank!("job", glitch; 1, 2, 3, 4, 5),
            (Self::Turn, false) => bank!("turn"; 1, 2, 3, 4, 5),
            (Self::Turn, true) => bank!("turn", glitch; 1, 2, 3, 4, 5),
            (Self::Tab, false) => bank!("tab"; 1, 2, 3, 4, 5),
            (Self::Tab, true) => bank!("tab", glitch; 1, 2, 3, 4, 5),
            (Self::All, false) => bank!("all"; 1, 2, 3, 4, 5, 6),
            (Self::All, true) => bank!("all", glitch; 1, 2, 3, 4, 5, 6),
            (Self::Perm, false) => bank!("perm"; 1, 2, 3, 4, 5),
            (Self::Perm, true) => bank!("perm", glitch; 1, 2, 3, 4, 5),
            (Self::Question, false) => bank!("question"; 1, 2, 3, 4),
            (Self::Question, true) => bank!("question", glitch; 1, 2, 3, 4),
            (Self::Error, false) => bank!("error"; 1, 2, 3, 4),
            (Self::Error, true) => bank!("error", glitch; 1, 2, 3, 4),
            (Self::Elsewhere, false) => bank!("elsewhere"; 1, 2, 3),
            (Self::Elsewhere, true) => bank!("elsewhere", glitch; 1, 2, 3),
            (Self::Subs, false) => bank!("subs"; 1, 2, 3, 4),
            (Self::Subs, true) => bank!("subs", glitch; 1, 2, 3, 4),
            (Self::Codexes, false) => bank!("codexes"; 1, 2, 3, 4),
            (Self::Codexes, true) => bank!("codexes", glitch; 1, 2, 3, 4),
            (Self::Jobs, false) => bank!("jobs"; 1, 2, 3, 4),
            (Self::Jobs, true) => bank!("jobs", glitch; 1, 2, 3, 4),
            (Self::Tasks, false) => bank!("tasks"; 1, 2, 3, 4),
            (Self::Tasks, true) => bank!("tasks", glitch; 1, 2, 3, 4),
            (Self::Tabs, false) => bank!("tabs"; 1, 2, 3, 4),
            (Self::Tabs, true) => bank!("tabs", glitch; 1, 2, 3, 4),
        };
        clips[count.map_or_else(|| random_range(0..clips.len()), |n| n.clamp(2, 5) - 2)]
    }

    pub fn group(self) -> Self {
        match self {
            Self::Sub => Self::Subs,
            Self::Codex => Self::Codexes,
            Self::Job => Self::Jobs,
            Self::Tab => Self::Tabs,
            _ => Self::Tasks,
        }
    }
}

pub(super) fn hum(plain: bool) -> Clip {
    let clips: &[Clip] = match if plain { 0 } else { random_range(0..10) } {
        0..=5 => bank!("hum-plain"; 1, 2, 3, 4, 5, 6),
        6..=7 => bank!("hum-glitch"; 1, 2, 3, 4),
        _ => bank!("hum-melody"; 1, 2, 3, 4, 5, 6),
    };
    clips[random_range(0..clips.len())]
}
