use crate::{composer::DraftPersistence, protocol::StretchSeen, shell::Desktop};
use gpui::SharedString;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{HashSet, VecDeque},
    fmt::Write as _,
    ops::Range,
    path::PathBuf,
};

pub(super) const LINK: &str = "#tarcsweb-stretch-";

#[derive(Default, Serialize, Deserialize)]
struct Preferences {
    entries: VecDeque<StretchEntry>,
    #[serde(skip)]
    reported: VecDeque<SharedString>,
}

#[derive(Serialize, Deserialize)]
struct StretchEntry {
    session: String,
    message: SharedString,
    open: HashSet<SharedString>,
    seen: HashSet<SharedString>,
}

thread_local! {
    static PREFERENCES: RefCell<Preferences> = RefCell::new(
        preferences_path()
            .and_then(|path| std::fs::File::open(path).ok())
            .and_then(|file| serde_json::from_reader(std::io::BufReader::new(file)).ok())
            .unwrap_or_default(),
    );
}

fn preferences_path() -> Option<PathBuf> {
    Some(
        DraftPersistence::directory()?
            .parent()?
            .join("desktop-stretches.json"),
    )
}

pub(super) fn restore_open(
    session: &str,
    message: &SharedString,
    open: &mut HashSet<SharedString>,
) {
    PREFERENCES.with_borrow(|prefs| {
        if let Some(entry) = prefs
            .entries
            .iter()
            .find(|entry| entry.session == session && &entry.message == message)
        {
            open.extend(entry.open.iter().cloned());
        }
    });
}

pub(super) fn save_open(
    session: &str,
    message: &SharedString,
    key: &str,
    open: &HashSet<SharedString>,
) {
    PREFERENCES.with_borrow_mut(|prefs| {
        let mut entry = prefs
            .entries
            .iter()
            .position(|entry| entry.session == session && &entry.message == message)
            .and_then(|index| prefs.entries.remove(index))
            .unwrap_or_else(|| StretchEntry {
                session: session.to_owned(),
                message: message.clone(),
                open: HashSet::new(),
                seen: HashSet::new(),
            });
        entry.open = open
            .iter()
            .filter(|key| key.parse::<usize>().is_ok())
            .cloned()
            .collect();
        if entry.open.contains(key) {
            entry.seen.insert(key.to_owned().into());
        }
        prefs.entries.push_front(entry);
        prefs.entries.truncate(300);
        if let Some(path) = preferences_path()
            && let Some(folder) = path.parent()
            && std::fs::create_dir_all(folder).is_ok()
        {
            let _ = DraftPersistence::replace(&path, prefs);
        }
    });
}

impl Desktop {
    pub(crate) fn stretch_seen_since_prompt(&self) -> Option<(StretchSeen, Vec<SharedString>)> {
        let session = self.store.current.as_deref()?;
        let rows: Vec<_> = self
            .store
            .active
            .transcript
            .rows
            .iter()
            .rev()
            .take_while(|row| row.kind != super::Kind::User)
            .filter(|row| row.kind == super::Kind::Assistant && row.text.contains("{{"))
            .collect();
        if rows.is_empty() {
            return None;
        }
        PREFERENCES.with_borrow(|prefs| {
            let mut seen = StretchSeen {
                opened: Vec::new(),
                unopened: Vec::new(),
            };
            let mut ids = Vec::new();
            for row in rows.into_iter().rev() {
                if prefs.reported.contains(&row.id) {
                    continue;
                }
                let entry = prefs
                    .entries
                    .iter()
                    .find(|entry| entry.session == session && entry.message == row.id);
                for stretch in parse(&row.text)
                    .into_iter()
                    .filter(|stretch| stretch.end > stretch.split && stretch.split > stretch.start)
                {
                    let open = entry.is_some_and(|entry| {
                        entry.seen.contains(stretch.start.to_string().as_str())
                    });
                    let shorts = if open {
                        &mut seen.opened
                    } else {
                        &mut seen.unopened
                    };
                    if shorts.len() < 50 {
                        let short = row.text[stretch.start + 2..stretch.split]
                            .trim()
                            .chars()
                            .take(300)
                            .collect::<String>();
                        if !short.is_empty() && !shorts.contains(&short) {
                            shorts.push(short);
                        }
                    }
                }
                ids.push(row.id.clone());
            }
            (!seen.opened.is_empty() || !seen.unopened.is_empty()).then_some((seen, ids))
        })
    }

    pub(crate) fn mark_stretches_reported(&self, ids: Vec<SharedString>) {
        PREFERENCES.with_borrow_mut(|prefs| {
            for id in ids {
                prefs.reported.push_front(id);
            }
            prefs.reported.truncate(500);
        });
    }
}

struct Stretch {
    start: usize,
    split: usize,
    end: usize,
}

pub(super) fn compose(
    source: &str,
    open: &HashSet<SharedString>,
    links: bool,
    live: bool,
) -> String {
    compose_with_tints(source, open, links, live, &mut Vec::new())
}

pub(super) fn compose_with_tints(
    source: &str,
    open: &HashSet<SharedString>,
    links: bool,
    live: bool,
    tints: &mut Vec<(usize, Range<usize>)>,
) -> String {
    let nodes = parse(source);
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut expanded = Vec::new();
    for node in nodes {
        if node.start < cursor || node.split == 0 {
            continue;
        }
        while expanded
            .last()
            .is_some_and(|(end, _, _, _)| *end < node.start)
        {
            close(
                &mut output,
                source,
                &mut cursor,
                &mut expanded,
                links,
                tints,
            );
        }
        let short = &source[node.start + 2..node.split];
        if node.end == 0 {
            if live {
                output.push_str(&source[cursor..node.start]);
                output.push_str(short);
                return output;
            }
            continue;
        }
        output.push_str(&source[cursor..node.start]);
        let key = node.start.to_string();
        if open.contains(key.as_str()) || short.contains('\n') {
            expanded.push((node.end, node.start, node.split, output.len()));
            cursor = node.split + 1;
        } else {
            if links {
                // One link per word: an inline object never wraps, and the web's short form does.
                for (part, word) in words(short).enumerate() {
                    if part > 0 {
                        output.push(' ');
                    }
                    output.push('[');
                    for ch in word.chars() {
                        if matches!(ch, '[' | ']' | '\\') {
                            output.push('\\');
                        }
                        output.push(ch);
                    }
                    let _ = match part {
                        0 => write!(output, "]({LINK}{key})"),
                        _ => write!(output, "]({LINK}{key}.{part})"),
                    };
                }
            } else {
                output.push_str(short);
            }
            cursor = node.end + 2;
        }
    }
    while !expanded.is_empty() {
        close(
            &mut output,
            source,
            &mut cursor,
            &mut expanded,
            links,
            tints,
        );
    }
    output.push_str(&source[cursor..]);
    output
}

/// Splits a short form at spaces outside code spans and `*` emphasis, so the markup stays whole.
pub(super) fn words(short: &str) -> impl Iterator<Item = &str> {
    let (mut ticks, mut stars, mut start) = (0, 0, 0);
    let mut cuts = Vec::new();
    for (at, ch) in short.char_indices() {
        match ch {
            '`' => ticks += 1,
            '*' => stars += 1,
            ' ' if ticks % 2 == 0 && stars % 2 == 0 => {
                cuts.push(&short[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    cuts.push(&short[start..]);
    cuts.into_iter().filter(|word| !word.is_empty())
}

/// The short form of each closed stretch, by key, for its accessible name.
pub(super) fn shorts(source: &str) -> std::collections::HashMap<usize, String> {
    parse(source)
        .into_iter()
        .filter(|node| node.split > node.start && node.end > node.split)
        .map(|node| (node.start, source[node.start + 2..node.split].trim().to_owned()))
        .collect()
}

pub(super) fn end_of(source: &str, key: &str) -> Option<usize> {
    let start = key.parse::<usize>().ok()?;
    parse(source)
        .into_iter()
        .find(|node| node.start == start)
        .map(|node| node.end)
}

pub(super) fn capture_key(source: &str, index: usize) -> Option<SharedString> {
    parse(source)
        .into_iter()
        .filter(|node| node.split > 0 && node.end > 0)
        .nth(index)
        .map(|node| node.start.to_string().into())
}

fn parse(source: &str) -> Vec<Stretch> {
    let mut nodes = Vec::new();
    let mut stack = Vec::new();
    let mut at = 0;
    let bytes = source.as_bytes();
    while at < bytes.len() {
        let rest = &bytes[at..];
        if let Some(end) = code_end(source, at) {
            at = end;
        } else if rest.starts_with(b"{{") && (at == 0 || bytes[at - 1] != b'\\') {
            stack.push(nodes.len());
            nodes.push(Stretch {
                start: at,
                split: 0,
                end: 0,
            });
            at += 2;
        } else if rest.starts_with(b"}}") && !stack.is_empty() {
            if let Some(index) = stack.pop() {
                nodes[index].end = at;
            }
            at += 2;
        } else {
            if bytes[at] == b'|'
                && (at == 0 || bytes[at - 1] != b'\\')
                && let Some(&index) = stack.last()
                && nodes[index].split == 0
            {
                nodes[index].split = at;
            }
            at += 1;
        }
    }

    nodes
}

fn close(
    output: &mut String,
    source: &str,
    cursor: &mut usize,
    expanded: &mut Vec<(usize, usize, usize, usize)>,
    links: bool,
    tints: &mut Vec<(usize, Range<usize>)>,
) {
    if let Some((end, start, split, offset)) = expanded.pop() {
        output.push_str(&source[*cursor..end]);
        if links {
            let short = &source[start + 2..split];
            mark_insertions(short, &output[offset..], offset, start, tints);
            if output.trim_end().ends_with("```") || output.trim_end().ends_with("~~~") {
                output.push_str("\n\n");
            }
            let _ = write!(output, " [«]({LINK}{start})");
        }
        *cursor = end + 2;
    }
}

fn mark_insertions(short: &str, long: &str, offset: usize, key: usize, tints: &mut Vec<(usize, Range<usize>)>) {
    let bare = |word: &str| {
        word.trim_matches(|ch: char| !ch.is_alphanumeric())
            .to_lowercase()
    };
    let short = short
        .split_whitespace()
        .map(bare)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>();
    let long_words = long
        .split_whitespace()
        .filter_map(|raw| {
            let word = bare(raw);
            let start = offset + (raw.as_ptr() as usize - long.as_ptr() as usize);
            (!word.is_empty()).then_some((word, start..start + raw.len()))
        })
        .collect::<Vec<_>>();
    let stride = long_words.len() + 1;
    if (short.len() + 1).saturating_mul(stride) > 65_536 {
        return;
    }
    let mut lengths = vec![0u16; (short.len() + 1) * stride];
    for i in (0..short.len()).rev() {
        for j in (0..long_words.len()).rev() {
            lengths[i * stride + j] = if short[i] == long_words[j].0 {
                lengths[(i + 1) * stride + j + 1] + 1
            } else {
                lengths[(i + 1) * stride + j].max(lengths[i * stride + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut run: Option<Range<usize>> = None;
    while j < long_words.len() {
        if i < short.len() && short[i] == long_words[j].0 {
            tints.extend(run.take().map(|range| (key, range)));
            i += 1;
            j += 1;
        } else if i < short.len() && lengths[(i + 1) * stride + j] >= lengths[i * stride + j + 1] {
            i += 1;
        } else {
            let word = &long_words[j].1;
            if let Some(run) = &mut run {
                run.end = word.end;
            } else {
                run = Some(word.clone());
            }
            j += 1;
        }
    }
    tints.extend(run.map(|range| (key, range)));
}

fn code_end(source: &str, at: usize) -> Option<usize> {
    let bytes = source.as_bytes();
    let marker = bytes[at];
    if !matches!(marker, b'`' | b'~') || (at > 0 && bytes[at - 1] == marker) {
        return None;
    }
    let run = bytes[at..].iter().take_while(|&&b| b == marker).count();
    let line = source[..at].rsplit('\n').next()?;
    let rest = &source[at + run..];
    if run >= 3 && line.trim().is_empty() {
        let Some((opening, body)) = rest.split_once('\n') else {
            return Some(source.len());
        };
        let mut offset = at + run + opening.len() + 1;
        for line in body.split_inclusive('\n') {
            offset += line.len();
            let text = line.trim();
            if text.len() >= run && text.bytes().all(|b| b == marker) {
                return Some(offset);
            }
        }
        return Some(source.len());
    }
    if marker != b'`' {
        return None;
    }
    let mut offset = at + run;
    for part in rest.split_inclusive('`') {
        offset += part.len();
        if part.ends_with('`') {
            let start = offset - 1;
            if bytes[start - 1] != marker
                && bytes[start..].iter().take_while(|&&b| b == marker).count() == run
            {
                return Some(start + run);
            }
        }
    }
    None
}
