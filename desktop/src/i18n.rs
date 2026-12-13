use std::{
    collections::HashMap,
    fmt::Display,
    path::PathBuf,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

static PT_BR: AtomicBool = AtomicBool::new(false);

// The same files the web client and the server read.
static CATALOG: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let files = [
        include_str!("../../server/locales/pt-BR/server-core.json"),
        include_str!("../../server/locales/pt-BR/shell.json"),
        include_str!("../../server/locales/pt-BR/settings.json"),
        include_str!("../../server/locales/pt-BR/conversation.json"),
        include_str!("../../server/locales/pt-BR/panels.json"),
        include_str!("../../server/locales/pt-BR/server.json"),
        include_str!("../../server/locales/pt-BR/desktop.json"),
        include_str!("../../server/locales/pt-BR/desktop-conversation.json"),
        include_str!("../../server/locales/pt-BR/desktop-panels.json"),
        include_str!("../../server/locales/pt-BR/metrics.json"),
        include_str!("../../server/locales/pt-BR/media.json"),
        include_str!("../../server/locales/pt-BR/content.json"),
    ];
    let mut all = HashMap::new();
    for file in files {
        match serde_json::from_str::<HashMap<String, String>>(file) {
            Ok(map) => all.extend(map),
            Err(error) => eprintln!("locale file is not valid JSON: {error}"),
        }
    }
    all
});

pub(crate) fn set_pt_br(on: bool) {
    PT_BR.store(on, Ordering::Relaxed);
}

pub(crate) fn pt_br() -> bool {
    PT_BR.load(Ordering::Relaxed)
}

/// Reads the language from the server's config file, for frames drawn before a server answers.
pub(crate) fn load() {
    #[derive(serde::Deserialize)]
    struct Config {
        language: Option<String>,
    }
    let set = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let path = set("CW_CONFIG").or_else(|| {
        let base = set("XDG_CONFIG_HOME").or_else(|| Some(std::env::home_dir()?.join(".config")))?;
        Some(base.join("tarcsweb/config.json"))
    });
    let config = path
        .and_then(|path| std::fs::read(path).ok())
        .and_then(|data| serde_json::from_slice::<Config>(&data).ok());
    set_pt_br(config.is_some_and(|config| config.language.as_deref() == Some("pt-BR")));
}

/// The English text is the key; `"Open##verb"` tells two meanings of one word apart.
/// Call it while rendering, never into a static: the language changes live.
pub(crate) fn tr(key: &'static str) -> &'static str {
    let found = PT_BR
        .load(Ordering::Relaxed)
        .then(|| CATALOG.get(key).map(String::as_str))
        .flatten();
    found.unwrap_or_else(|| key.split("##").next().unwrap_or(key))
}

/// `trf("{n} files", &[("n", &count)])`
pub(crate) fn trf(key: &'static str, vars: &[(&str, &dyn Display)]) -> String {
    let mut rest = tr(key);
    let mut out = String::with_capacity(rest.len() + 16);
    // One pass, so a value that itself holds braces is never filled again.
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at + 1..];
        let hit = tail.find('}').and_then(|end| {
            let var = vars.iter().find(|(name, _)| *name == &tail[..end])?;
            Some((end, var.1))
        });
        match hit {
            Some((end, value)) => {
                out.push_str(&value.to_string());
                rest = &tail[end + 1..];
            }
            None => {
                out.push('{');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}
