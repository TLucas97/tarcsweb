use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
};

const MANAGED: &str = "X-Tarcsweb-Managed=true";
const NATIVE_ENTRY: &str = include_str!("../linux/dev.tarcsweb.gpui.desktop");

pub fn install_appimage(data_dir: &Path, appimage: &Path) -> io::Result<()> {
    let appimage = appimage
        .to_str()
        .filter(|path| appimage.is_absolute() && !path.contains(['\r', '\n', '=']))
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Invalid AppImage path for Exec"))?;

    // Exec quoting is applied after desktop-entry string unescaping.
    let escaped = appimage
        .replace('\\', "\\\\\\\\")
        .replace('"', "\\\\\"")
        .replace('$', "\\\\$")
        .replace('`', "\\\\`")
        .replace('\t', "\\t")
        .replace('%', "%%");
    // GIO checks the executable before expanding desktop-entry field codes.
    let executable = if appimage.contains('%') {
        format!("/usr/bin/env -- \"{escaped}\"")
    } else {
        format!("\"{escaped}\"")
    };

    for (size, icon) in [
        ("32x32", include_bytes!("../icons/32x32.png").as_slice()),
        ("128x128", include_bytes!("../icons/128x128.png").as_slice()),
        (
            "256x256",
            include_bytes!("../icons/128x128@2x.png").as_slice(),
        ),
    ] {
        let path = data_dir.join(format!("icons/hicolor/{size}/apps/tarcsweb.png"));
        if !fs::read(&path).is_ok_and(|existing| existing == icon) {
            replace_file(&path, icon)?;
        }
    }

    for (app_id, entry) in [
        (
            "tarcsweb",
            NATIVE_ENTRY.replace("dev.tarcsweb.gpui", "tarcsweb"),
        ),
        ("dev.tarcsweb.gpui", NATIVE_ENTRY.to_owned()),
    ] {
        let path = data_dir.join(format!("applications/{app_id}.desktop"));
        let contents = format!(
            "{}{MANAGED}\n",
            entry.replace("Exec=tarcsweb", &format!("Exec={executable}"))
        );
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                let existing = fs::read(&path)?;
                if existing == contents.as_bytes()
                    || !existing
                        .split(|&byte| byte == b'\n')
                        .any(|line| line == MANAGED.as_bytes())
                {
                    continue;
                }
            }
            Ok(_) => continue,
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        replace_file(&path, contents.as_bytes())?;
    }
    Ok(())
}

fn replace_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    fs::create_dir_all(path.parent().unwrap())?;
    let temp = path.with_extension(format!("tarcsweb-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let result = file
        .write_all(contents)
        .and_then(|()| file.set_permissions(fs::Permissions::from_mode(0o644)))
        .and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}
