use web_sys::KeyboardEvent;

pub fn key_label(ev: &KeyboardEvent) -> Option<String> {
    let raw = ev.key();
    let key = match raw.as_str() {
        "Control" | "Alt" | "Shift" | "Meta" | "Dead" | "Unidentified" | "Escape" => return None,
        " " => "Space".to_owned(),
        key if key.chars().count() == 1 => key.to_uppercase(),
        key => key.to_owned(),
    };
    let mut parts = Vec::new();
    if ev.ctrl_key() {
        parts.push("Ctrl");
    }
    if ev.alt_key() {
        parts.push("Alt");
    }
    if ev.shift_key() {
        parts.push("Shift");
    }
    if ev.meta_key() {
        parts.push("Meta");
    }
    parts.push(&key);
    Some(parts.join("+"))
}
