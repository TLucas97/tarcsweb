use gpui::{Keystroke, Modifiers};

// One key press as DevTools Input.dispatchKeyEvent takes it; shared by the Browser panel and live cards.
pub(crate) struct KeyInput {
    pub key: String,
    pub code: String,
    pub key_code: u8,
    pub text: String,
    pub mods: f64,
}

pub(crate) fn is_paste(key: &Keystroke) -> bool {
    let m = key.modifiers;
    key.key == "v" && (m.control || m.platform) && !m.alt
}

pub(crate) fn key_input(key: &Keystroke, down: bool) -> KeyInput {
    let m = key.modifiers;
    let (name, code, key_code) = browser_key(&key.key);
    let printable = key.key_char.as_deref().filter(|text| !text.chars().any(char::is_control));
    let text = if down && !m.control && !m.platform {
        if name == "Enter" {
            "\r"
        } else {
            printable.unwrap_or("")
        }
    } else {
        ""
    };
    KeyInput {
        key: printable.unwrap_or(&name).to_owned(),
        code,
        key_code,
        text: text.to_owned(),
        mods: modifiers(m),
    }
}

// DevTools modifier bits: Alt 1, Ctrl 2, Meta 4, Shift 8.
pub(crate) fn modifiers(m: Modifiers) -> f64 {
    f64::from(
        u8::from(m.alt)
            | (u8::from(m.control) << 1)
            | (u8::from(m.platform) << 2)
            | (u8::from(m.shift) << 3),
    )
}

fn browser_key(key: &str) -> (String, String, u8) {
    let (dom, number) = match key {
        "enter" => ("Enter", 13),
        "escape" => ("Escape", 27),
        "tab" => ("Tab", 9),
        "backspace" => ("Backspace", 8),
        "delete" => ("Delete", 46),
        "insert" => ("Insert", 45),
        "left" => ("ArrowLeft", 37),
        "up" => ("ArrowUp", 38),
        "right" => ("ArrowRight", 39),
        "down" => ("ArrowDown", 40),
        "pageup" => ("PageUp", 33),
        "pagedown" => ("PageDown", 34),
        "home" => ("Home", 36),
        "end" => ("End", 35),
        "space" => return (" ".to_owned(), "Space".to_owned(), 32),
        _ => {
            if let [byte] = key.as_bytes() {
                let key_code = byte.to_ascii_uppercase();
                let code = if byte.is_ascii_alphabetic() {
                    format!("Key{}", char::from(key_code))
                } else if byte.is_ascii_digit() {
                    format!("Digit{}", char::from(*byte))
                } else {
                    String::new()
                };
                return (key.to_owned(), code, key_code);
            }
            return (key.to_owned(), String::new(), 0);
        }
    };
    (dom.to_owned(), dom.to_owned(), number)
}
