//! Shortcuts the user can change. A changed key is translated to the built-in one, so the rest of
//! xagy only knows the built-in keys.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub struct Action {
    /// Name in the `[keys]` part of the config.
    pub id: &'static str,
    pub default: &'static str,
    pub help: &'static str,
}

const fn action(id: &'static str, default: &'static str, help: &'static str) -> Action {
    Action { id, default, help }
}

pub const ACTIONS: &[Action] = &[
    action("resume", "ctrl+p", "Resume a past conversation"),
    action("model", "alt+m", "Choose the model"),
    action("mode", "shift+tab", "Switch to the next agent mode"),
    action("theme", "alt+t", "Choose the theme"),
    action("settings", "alt+s", "Open settings"),
    action("usage", "alt+u", "Show token usage and quota"),
    action("voice", "alt+v", "Talk instead of typing"),
    action("editor", "alt+e", "Write the prompt in your editor"),
    action("thinking-panel", "alt+1", "Show or hide Thinking"),
    action("activity-panel", "alt+2", "Show or hide Live Activity"),
    action("thinking", "ctrl+t", "Expand the latest thinking block"),
    action("previous-prompt", "alt+[", "Jump to the previous prompt"),
    action("next-prompt", "alt+]", "Jump to the next prompt"),
    action("copy-code", "ctrl+y", "Copy the latest code block"),
    action("background", "ctrl+g", "Transparent or solid background"),
    action(
        "paste-image",
        "ctrl+v",
        "Attach an image from the clipboard",
    ),
    action(
        "paste-text",
        "ctrl+shift+v",
        "Paste text from the clipboard",
    ),
    action("preview-image", "alt+p", "Enlarge the attached image"),
    action("remove-image", "alt+x", "Remove the last attached image"),
];

/// Keys that edit text or work in lists. Using them for something else would break typing.
const RESERVED: &[&str] = &[
    "ctrl+c",
    "ctrl+a",
    "ctrl+b",
    "ctrl+d",
    "ctrl+e",
    "ctrl+f",
    "ctrl+h",
    "ctrl+i",
    "ctrl+j",
    "ctrl+k",
    "ctrl+m",
    "ctrl+n",
    "ctrl+r",
    "ctrl+u",
    "ctrl+w",
    "ctrl+z",
    "ctrl+shift+z",
    "ctrl+[",
    "ctrl+space",
    "alt+b",
    "alt+d",
    "alt+f",
    "alt+r",
    "alt+shift+x",
];

/// One spelling for each key, whatever the terminal sends.
fn normalize(key: KeyEvent) -> (KeyCode, KeyModifiers) {
    let mut mods =
        key.modifiers & (KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    let code = match key.code {
        KeyCode::Char(c) if c.is_alphabetic() => {
            if c.is_uppercase() {
                mods |= KeyModifiers::SHIFT;
            }
            KeyCode::Char(c.to_lowercase().next().unwrap_or(c))
        }
        // Whether `?` needs Shift depends on the keyboard
        KeyCode::Char(c) => {
            mods -= KeyModifiers::SHIFT;
            KeyCode::Char(c)
        }
        KeyCode::BackTab => {
            mods |= KeyModifiers::SHIFT;
            KeyCode::BackTab
        }
        KeyCode::Tab if mods.contains(KeyModifiers::SHIFT) => KeyCode::BackTab,
        code => code,
    };
    (code, mods)
}

/// `Ctrl+Shift+V` → the key. None if the text is not a key.
pub fn parse(text: &str) -> Option<KeyEvent> {
    let mut rest = text.trim();
    let mut mods = KeyModifiers::NONE;
    while let Some((first, tail)) = rest
        .split_once('+')
        .filter(|(f, t)| !f.is_empty() && !t.is_empty())
    {
        mods |= match first.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => KeyModifiers::CONTROL,
            "alt" | "option" | "meta" => KeyModifiers::ALT,
            "shift" => KeyModifiers::SHIFT,
            _ => return None,
        };
        rest = tail.trim();
    }
    let mut chars = rest.chars();
    let code = match (chars.next()?, chars.next()) {
        (c, None) => KeyCode::Char(c),
        (c, Some(_)) => match rest.to_ascii_lowercase().as_str() {
            "space" => KeyCode::Char(' '),
            "tab" => KeyCode::Tab,
            "insert" | "ins" => KeyCode::Insert,
            "delete" | "del" => KeyCode::Delete,
            "home" => KeyCode::Home,
            "end" => KeyCode::End,
            "pageup" => KeyCode::PageUp,
            "pagedown" => KeyCode::PageDown,
            "up" => KeyCode::Up,
            "down" => KeyCode::Down,
            "left" => KeyCode::Left,
            "right" => KeyCode::Right,
            "enter" => KeyCode::Enter,
            "esc" => KeyCode::Esc,
            "backspace" => KeyCode::Backspace,
            _ if matches!(c, 'f' | 'F') => {
                KeyCode::F(rest[1..].parse().ok().filter(|n| (1..=24).contains(n))?)
            }
            _ => return None,
        },
    };
    let (code, mods) = normalize(KeyEvent::new(code, mods));
    Some(KeyEvent::new(code, mods))
}

/// The key as it is written in the config, such as `ctrl+shift+v`.
pub fn config_name(key: KeyEvent) -> Option<String> {
    let (code, mods) = normalize(key);
    let name = match code {
        KeyCode::Char(' ') => "space".to_string(),
        KeyCode::Char(c) => c.to_string(),
        KeyCode::F(n) => format!("f{n}"),
        KeyCode::BackTab | KeyCode::Tab => "tab".to_string(),
        KeyCode::Insert => "insert".to_string(),
        KeyCode::Delete => "delete".to_string(),
        KeyCode::Home => "home".to_string(),
        KeyCode::End => "end".to_string(),
        KeyCode::PageUp => "pageup".to_string(),
        KeyCode::PageDown => "pagedown".to_string(),
        KeyCode::Up => "up".to_string(),
        KeyCode::Down => "down".to_string(),
        KeyCode::Left => "left".to_string(),
        KeyCode::Right => "right".to_string(),
        KeyCode::Enter => "enter".to_string(),
        KeyCode::Esc => "esc".to_string(),
        KeyCode::Backspace => "backspace".to_string(),
        _ => return None,
    };
    let mut out = String::new();
    for (flag, text) in [
        (KeyModifiers::CONTROL, "ctrl+"),
        (KeyModifiers::ALT, "alt+"),
        (KeyModifiers::SHIFT, "shift+"),
    ] {
        if mods.contains(flag) {
            out.push_str(text);
        }
    }
    Some(out + &name)
}

/// `ctrl+p` → `Ctrl+P`
pub fn display(name: &str) -> String {
    let last = name.rsplit('+').next().unwrap_or(name);
    let last = if last.is_empty() { "+" } else { last };
    let prefix = &name[..name.len() - last.len()];
    let upper = |part: &str| {
        let mut chars = part.chars();
        chars
            .next()
            .map(|c| c.to_uppercase().chain(chars).collect::<String>())
            .unwrap_or_default()
    };
    let mut out: String = prefix
        .split('+')
        .filter(|p| !p.is_empty())
        .map(|p| upper(p) + "+")
        .collect();
    out.push_str(&upper(last));
    out
}

pub type Keys = BTreeMap<String, toml::Value>;

/// The user's key for an action. `Some(None)` means it has none. None: the default applies, also
/// if the config has something that is not a key.
fn custom(keys: &Keys, action: &Action) -> Option<Option<KeyEvent>> {
    let text = keys.get(action.id)?.as_str()?;
    if text.eq_ignore_ascii_case("none") || text.is_empty() {
        return Some(None);
    }
    parse(text).map(Some)
}

/// The key that works for this action now, in config spelling. Empty if it has none.
pub fn current(keys: &Keys, action: &Action) -> String {
    match custom(keys, action) {
        Some(Some(key)) => config_name(key).unwrap_or_default(),
        Some(None) => String::new(),
        None => action.default.to_string(),
    }
}

/// What the rest of xagy should see when this key is pressed. None if it does nothing anymore.
pub fn translate(keys: &Keys, key: KeyEvent) -> Option<KeyEvent> {
    if keys.is_empty() {
        return Some(key);
    }
    let pressed = normalize(key);
    for action in ACTIONS {
        if let Some(Some(k)) = custom(keys, action)
            && normalize(k) == pressed
        {
            return parse(action.default);
        }
    }
    let moved = ACTIONS
        .iter()
        .any(|a| custom(keys, a).is_some() && parse(a.default).map(normalize) == Some(pressed));
    (!moved).then_some(key)
}

/// Why this key cannot be used for the action, or its config spelling.
pub fn check(keys: &Keys, id: &str, key: KeyEvent) -> Result<String, String> {
    let name = config_name(key).ok_or("This key cannot be used")?;
    let (code, mods) = normalize(key);
    let shown = display(&name);
    let modified = mods.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
    let letter = matches!(code, KeyCode::Char(_));
    if !(matches!(code, KeyCode::F(_)) || modified && letter || code == KeyCode::BackTab) {
        return Err(format!(
            "{shown}: use Ctrl or Alt with a letter, or an F key"
        ));
    }
    if RESERVED.contains(&name.as_str()) {
        return Err(format!("{shown} is needed for typing and lists"));
    }
    match ACTIONS
        .iter()
        .find(|a| a.id != id && current(keys, a) == name)
    {
        Some(other) => Err(format!("{shown} is already used: {}", other.help)),
        None => Ok(name),
    }
}

/// A help text with the user's keys instead of the built-in ones.
pub fn with_current_keys(keys: &Keys, text: &str) -> String {
    let word = |word: &str| {
        let part = word.trim_matches(['(', ')']);
        let changed = ACTIONS
            .iter()
            .find(|a| display(a.default) == part && custom(keys, a).is_some());
        match changed.map(|a| current(keys, a)) {
            Some(name) if name.is_empty() => word.replace(part, "no key"),
            Some(name) => word.replace(part, &display(&name)),
            None => word.to_string(),
        }
    };
    text.split(' ').map(word).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_survives_a_round_trip() {
        for a in ACTIONS {
            let key = parse(a.default).unwrap();
            assert_eq!(config_name(key).as_deref(), Some(a.default), "{}", a.id);
            assert!(!RESERVED.contains(&a.default), "{}", a.id);
        }
        for name in ["f12", "alt++", "ctrl+space", "alt+shift+x", "ctrl+é"] {
            assert_eq!(config_name(parse(name).unwrap()).as_deref(), Some(name));
        }
        for bad in ["", "ctrl+", "hyper+x", "f99", "fx", "ctrl+nope"] {
            assert!(parse(bad).is_none(), "{bad}");
        }
        assert_eq!(display("ctrl+shift+v"), "Ctrl+Shift+V");
        assert_eq!(display("alt++"), "Alt++");
        assert_eq!(display("f5"), "F5");
    }

    #[test]
    fn terminals_spell_shift_differently() {
        let a = KeyEvent::new(KeyCode::Char('V'), KeyModifiers::CONTROL);
        let b = KeyEvent::new(
            KeyCode::Char('v'),
            KeyModifiers::CONTROL | KeyModifiers::SHIFT,
        );
        assert_eq!(config_name(a), config_name(b));
        let tab = KeyEvent::new(KeyCode::BackTab, KeyModifiers::NONE);
        assert_eq!(config_name(tab).as_deref(), Some("shift+tab"));
    }

    #[test]
    fn a_changed_key_replaces_the_old_one() {
        let mut keys = Keys::new();
        let press = |name: &str| parse(name).unwrap();
        assert_eq!(translate(&keys, press("alt+m")), Some(press("alt+m")));

        keys.insert("model".into(), "f3".into());
        assert_eq!(translate(&keys, press("f3")), Some(press("alt+m")));
        assert_eq!(translate(&keys, press("alt+m")), None);
        assert_eq!(translate(&keys, press("a")), Some(press("a")));

        // Two actions can swap their keys
        keys.insert("model".into(), "alt+t".into());
        keys.insert("theme".into(), "alt+m".into());
        assert_eq!(translate(&keys, press("alt+t")), Some(press("alt+m")));
        assert_eq!(translate(&keys, press("alt+m")), Some(press("alt+t")));

        assert_eq!(with_current_keys(&keys, "Alt+M / /model"), "Alt+T / /model");

        // Nonsense in the config keeps the default
        keys.insert("model".into(), "banana".into());
        keys.remove("theme");
        assert_eq!(translate(&keys, press("alt+m")), Some(press("alt+m")));

        assert!(check(&keys, "model", press("ctrl+w")).is_err());
        assert!(check(&keys, "model", press("x")).is_err());
        assert!(check(&keys, "model", press("alt+t")).is_err());
        assert_eq!(check(&keys, "model", press("f9")).as_deref(), Ok("f9"));
    }
}
