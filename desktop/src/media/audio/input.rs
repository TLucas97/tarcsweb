use crate::{conversation::images::ConversationImage, shell::Desktop};
use gpui::{App, WeakEntity, Window};
use gpui_component::Root;
use std::{
    fs::File,
    io::Read,
    process::{Command, Stdio},
};

const MAX_ENCODED: u64 = 48 * 1024 * 1024;

pub(in crate::media) enum ReadError {
    Invalid,
    TooLarge,
}

pub(in crate::media) fn read_media(input: ConversationImage) -> Result<Vec<u8>, ReadError> {
    let mut bytes = Vec::new();
    match input {
        ConversationImage::Local(path) => {
            let file = File::open(path).map_err(|_| ReadError::Invalid)?;
            let metadata = file.metadata().map_err(|_| ReadError::Invalid)?;
            if !metadata.is_file() {
                return Err(ReadError::Invalid);
            }
            if metadata.len() > MAX_ENCODED {
                return Err(ReadError::TooLarge);
            }
            file.take(MAX_ENCODED + 1)
                .read_to_end(&mut bytes)
                .map_err(|_| ReadError::Invalid)?;
        }
        ConversationImage::Remote(url) => {
            let mut child = Command::new("curl")
                .args([
                    "-q",
                    "--silent",
                    "--fail",
                    "--proto",
                    "=http,https",
                    "--max-time",
                    "15",
                    "--connect-timeout",
                    "4",
                    "--url",
                    &url,
                ])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|_| ReadError::Invalid)?;
            let read = child
                .stdout
                .take()
                .and_then(|stdout| stdout.take(MAX_ENCODED + 1).read_to_end(&mut bytes).ok());
            let too_large = bytes.len() as u64 > MAX_ENCODED;
            if read.is_none() || too_large {
                let _ = child.kill();
            }
            let status = child.wait().map_err(|_| ReadError::Invalid)?;
            if too_large {
                return Err(ReadError::TooLarge);
            }
            if !status.success() || read.is_none() {
                return Err(ReadError::Invalid);
            }
        }
    }
    if bytes.len() as u64 > MAX_ENCODED {
        Err(ReadError::TooLarge)
    } else if bytes.is_empty() {
        Err(ReadError::Invalid)
    } else {
        Ok(bytes)
    }
}

pub(in crate::media) fn dev_desktop(window: &Window, cx: &App) -> Option<WeakEntity<Desktop>> {
    window
        .root::<Root>()
        .flatten()
        .and_then(|root| root.read(cx).view().clone().downcast::<Desktop>().ok())
        .map(|desktop| desktop.downgrade())
}
