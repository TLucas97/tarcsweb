// Media shown twice in one turn (web shownMedia.ts): earlier renders of a file the turn delivers later fold to one line.
use super::rows::Tool;
use crate::protocol::{ServerEvent, ToolDetail};

// Where relative and ~ paths in tool rows point: the session folder and the home folder (empty when not known).
#[derive(Clone, Default)]
pub(crate) struct PathRoot {
    pub(crate) cwd: String,
    pub(crate) home: String,
}

const IMAGE_EXTS: [&str; 5] = [".png", ".jpg", ".jpeg", ".webp", ".gif"];

fn home_dir(path: &str) -> Option<usize> {
    if path.starts_with("/root/") {
        return Some(5);
    }
    let rest = path.strip_prefix("/home/").or_else(|| path.strip_prefix("/Users/"))?;
    let user = rest.find('/')?;
    (user > 0).then_some(path.len() - rest.len() + user)
}

fn asset_key(path: &str) -> Option<String> {
    let (dir, file) = path.rsplit_once('/')?;
    let (_, id) = dir.rsplit_once("/assets/")?;
    let revision = file.strip_prefix('r')?.split_once('.')?.0;
    (id.len() == 36 && !revision.is_empty() && revision.bytes().all(|b| b.is_ascii_digit()))
        .then(|| format!("asset:{id}:{revision}"))
}

// Every name one file goes by: its absolute path, the same under ~, and a content asset's id and revision.
fn file_keys(path: &str, root: &PathRoot) -> Vec<String> {
    let path = path.trim();
    let path = match path.strip_prefix("~/") {
        Some(rest) if !root.home.is_empty() => format!("{}/{rest}", root.home),
        None if !path.starts_with('/') && !root.cwd.is_empty() => {
            format!("{}/{}", root.cwd, path.strip_prefix("./").unwrap_or(path))
        }
        _ => path.to_owned(),
    };
    let home = if !root.home.is_empty() && path.starts_with(&format!("{}/", root.home)) {
        Some(root.home.len())
    } else {
        home_dir(&path)
    };
    let mut keys = Vec::with_capacity(3);
    if let Some(at) = home {
        keys.push(format!("~{}", &path[at..]));
    }
    keys.extend(asset_key(&path));
    keys.push(path);
    keys
}

fn revision_keys(id: &str, revision: f64, path: &str, root: &PathRoot) -> Vec<String> {
    let mut keys = file_keys(path, root);
    keys.push(format!("asset:{id}:{revision}"));
    keys
}

fn result(tool: &Tool) -> Option<&ServerEvent> {
    tool.result.as_deref().filter(|event| matches!(event, ServerEvent::ToolResult { error: None, .. }))
}

// The files a call draws while the agent works, each with all its keys; None when it draws none or still waits on the user.
pub(super) fn media_of(tool: &Tool, root: &PathRoot) -> Option<Vec<Vec<String>>> {
    if tool.replaced {
        return None;
    }
    let ServerEvent::ToolResult { img, images, job, .. } = result(tool)? else {
        return None;
    };
    match &tool.detail {
        None if tool.name == "Read" && img.is_some() => Some(vec![file_keys(&tool.summary, root)]),
        Some(ToolDetail::Picture { .. } | ToolDetail::Image { .. }) => {
            let images = images.as_ref().filter(|images| !images.is_empty())?;
            Some(images.iter().map(|image| file_keys(&image.path, root)).collect())
        }
        Some(ToolDetail::ContentJob { job: card }) => {
            let job = job.as_ref().unwrap_or(card);
            Some(vec![vec![format!("asset:{}:{}", job.asset_id.as_ref()?, job.revision?)]])
        }
        Some(ToolDetail::Review { review }) if !review.candidates.is_empty() => Some(
            review.candidates.iter().map(|c| revision_keys(&c.id, c.revision, &c.path, root)).collect(),
        ),
        _ => None,
    }
}

// Keys of the files a call hands to the user: show_image and content_review.
pub(super) fn delivered_by(tool: &Tool, root: &PathRoot) -> Vec<String> {
    if tool.replaced {
        return Vec::new();
    }
    match &tool.detail {
        Some(ToolDetail::Picture { .. }) => match result(tool) {
            Some(ServerEvent::ToolResult { images: Some(images), .. }) => {
                images.iter().flat_map(|image| file_keys(&image.path, root)).collect()
            }
            _ => Vec::new(),
        },
        Some(ToolDetail::Review { review }) if !tool.partial => {
            review.candidates.iter().flat_map(|c| revision_keys(&c.id, c.revision, &c.path, root)).collect()
        }
        _ => Vec::new(),
    }
}

// The path of a line a reply draws as a picture: a bare absolute image path, or a Markdown image of one.
fn image_line(line: &str) -> Option<&str> {
    let bare = line.trim();
    let bare = bare.strip_prefix("- ").or_else(|| bare.strip_prefix("* ")).map_or(bare, str::trim_start);
    if bare.starts_with('/')
        && IMAGE_EXTS.iter().any(|ext| {
            bare.len() > ext.len() && bare.get(bare.len() - ext.len()..).is_some_and(|tail| tail.eq_ignore_ascii_case(ext))
        })
    {
        return Some(bare);
    }
    let (_, rest) = line.split_once("![")?;
    let (_, rest) = rest.split_once("](")?;
    let path = rest.split_once(')')?.0.trim_start_matches('<').trim_end_matches('>');
    (path.starts_with('/') || path.starts_with("~/")).then_some(path)
}

pub(super) fn has_image_line(text: &str) -> bool {
    text.lines().any(|line| image_line(line).is_some())
}

pub(super) fn reply_keys(text: &str, root: &PathRoot) -> Vec<String> {
    if !text.contains(['.', '!']) {
        return Vec::new();
    }
    text.lines().filter_map(image_line).flat_map(|path| file_keys(path, root)).collect()
}

// True when every file of the call is shown again later in its turn.
pub(super) fn shown_later(media: Option<Vec<Vec<String>>>, later: &std::collections::HashSet<String>) -> bool {
    media.is_some_and(|media| media.iter().all(|keys| keys.iter().any(|key| later.contains(key))))
}

// The folded line's name: the file name, or the card's own title.
pub(super) fn shown_name(tool: &Tool) -> String {
    let base = |path: &str| path.rsplit('/').next().unwrap_or(path).to_owned();
    match (&tool.detail, tool.result.as_deref()) {
        (None, _) => base(&tool.summary),
        (Some(ToolDetail::ContentJob { job }), _) => job.title.clone(),
        (Some(ToolDetail::Review { review }), _) => review.title.clone(),
        (_, Some(ServerEvent::ToolResult { images: Some(images), .. })) if !images.is_empty() => {
            let first = base(&images[0].path);
            if images.len() > 1 { format!("{first} +{}", images.len() - 1) } else { first }
        }
        _ => String::new(),
    }
}
