//! Slash commands that xagy answers itself.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    /// Runs as soon as it is chosen.
    Native,
    /// Needs text after the name, so choosing it only fills it in.
    NeedsText,
}

#[derive(Debug, Clone, Copy)]
pub struct LocalCommand {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub help: &'static str,
    pub kind: CommandKind,
}

const fn cmd(
    name: &'static str,
    aliases: &'static [&'static str],
    help: &'static str,
    kind: CommandKind,
) -> LocalCommand {
    LocalCommand {
        name,
        aliases,
        help,
        kind,
    }
}

use CommandKind::{Native, NeedsText};

pub const COMMANDS: &[LocalCommand] = &[
    cmd(
        "usage",
        &["quota"],
        "Show token usage and account quota (Alt+U)",
        Native,
    ),
    cmd(
        "settings",
        &["config"],
        "Edit agy and xagy settings (Alt+S)",
        Native,
    ),
    cmd(
        "resume",
        &["sessions", "switch", "conversation"],
        "Resume a past conversation (Ctrl+P)",
        Native,
    ),
    cmd("model", &[], "Choose the model (Alt+M)", Native),
    cmd(
        "effort",
        &[],
        "Set the thinking level, e.g. /effort high",
        Native,
    ),
    cmd("mode", &[], "Choose the agent mode (Shift+Tab)", Native),
    cmd("new", &["clear"], "Start a new conversation", Native),
    cmd(
        "fork",
        &["branch"],
        "Copy this conversation (/fork pick or /fork <n> for earlier turns)",
        Native,
    ),
    cmd(
        "btw",
        &[],
        "Ask a side question without changing this conversation",
        NeedsText,
    ),
    cmd("add-dir", &[], "Add a folder to the workspace", NeedsText),
    cmd(
        "attach",
        &[],
        "Attach an image, audio, video or PDF file",
        NeedsText,
    ),
    cmd(
        "copy",
        &[],
        "Copy the last answer, or /copy 2 for the one before",
        Native,
    ),
    cmd("diff", &[], "Show changed files", Native),
    cmd(
        "context",
        &[],
        "Show how full the context window is",
        Native,
    ),
    cmd("thinking", &[], "Expand or collapse all thinking", Native),
    cmd("open", &[], "Open a file in your editor", NeedsText),
    cmd(
        "mcp",
        &[],
        "List MCP servers, or /mcp enable <name>",
        Native,
    ),
    cmd(
        "plugins",
        &["plugin"],
        "List plugins, or /plugin install <name>",
        Native,
    ),
    cmd(
        "skills",
        &[],
        "List the commands and skills agy offers",
        Native,
    ),
    cmd("agents", &[], "List custom agents", Native),
    cmd("changelog", &[], "Show what is new in agy", Native),
    cmd("theme", &[], "Choose the theme (Alt+T)", Native),
    cmd(
        "background",
        &["bg"],
        "Solid background color (non-glass)",
        Native,
    ),
    cmd(
        "glass",
        &[],
        "Transparent or solid background (Ctrl+G)",
        Native,
    ),
    cmd("vim", &[], "Turn vim keys on or off", Native),
    cmd("login", &[], "Sign in, or switch account", Native),
    cmd("logout", &[], "Sign out of agy", Native),
    cmd(
        "doctor",
        &[],
        "Check for problems and how to fix them",
        Native,
    ),
    cmd(
        "reconnect",
        &[],
        "Restart agy and reopen this conversation",
        Native,
    ),
    cmd("update", &[], "Update agy", Native),
    cmd(
        "agy",
        &[],
        "Open this conversation in agy (or pass args like --remote-agent)",
        Native,
    ),
    cmd("help", &[], "Show keys and commands", Native),
    cmd("quit", &["exit"], "Quit xagy", Native),
    cmd(
        "artifact",
        &["plans"],
        "Read and answer plans agy wrote",
        Native,
    ),
    cmd(
        "codesearch",
        &["cs", "search"],
        "Search code in the workspace",
        Native,
    ),
    cmd("credits", &[], "Show AI credits", Native),
    cmd("feedback", &["bug"], "Report a problem", Native),
    cmd("hooks", &[], "Turn hooks on or off", Native),
    cmd("keybindings", &["keys"], "Change shortcuts", Native),
    cmd(
        "permissions",
        &[],
        "Choose what agy may do without asking",
        Native,
    ),
    cmd("projects", &[], "Work in another folder or project", Native),
    cmd(
        "remote-agent",
        &["remote"],
        "Open cloud Remote Agents in agy",
        Native,
    ),
    cmd(
        "remote-control",
        &[],
        "Remote Control & Antigravity Mobile (live, on, off, pair, name)",
        Native,
    ),
    cmd("rename", &[], "Rename this conversation", Native),
    cmd("rewind", &["undo"], "Go back to an earlier message", Native),
    cmd("statusline", &[], "Choose what the top line shows", Native),
    cmd("tasks", &["ps"], "Show and stop running commands", Native),
    cmd("title", &[], "Choose what the window title shows", Native),
    cmd(
        "voice",
        &["record"],
        "Talk instead of typing (Alt+V)",
        Native,
    ),
];

pub fn find(name: &str) -> Option<&'static LocalCommand> {
    COMMANDS
        .iter()
        .find(|c| c.name == name || c.aliases.contains(&name))
}

/// The command someone probably meant.
pub fn closest(name: &str, names: &[String]) -> Option<String> {
    let name = name.to_lowercase();
    let starts = names
        .iter()
        .filter(|n| name.len() > 1 && (n.starts_with(&name) || name.starts_with(n.as_str())));
    if let Some(found) = starts.min_by_key(|n| n.len().abs_diff(name.len())) {
        return Some(found.clone());
    }
    let allowed = if name.len() > 4 { 2 } else { 1 };
    names
        .iter()
        .map(|n| (distance(&name, n), n))
        .filter(|(d, _)| *d <= allowed)
        .min_by_key(|(d, _)| *d)
        .map(|(_, n)| n.clone())
}

/// How many letters have to change.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut before = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let change = before + usize::from(ca != *cb);
            before = row[j + 1];
            row[j + 1] = change.min(row[j] + 1).min(row[j + 1] + 1);
        }
    }
    row[b.len()]
}

/// Split `/name rest`. None if the text is not shaped like a command, such as a file path.
pub fn split_command(text: &str) -> Option<(&str, &str)> {
    let body = text.strip_prefix('/')?;
    let end = body.find(char::is_whitespace).unwrap_or(body.len());
    let (name, rest) = body.split_at(end);
    let looks_like_name = name.starts_with(|c: char| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':'));
    looks_like_name.then(|| (name, rest.trim()))
}

/// Split arguments on spaces, keeping quoted parts together.
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quote = None;
    let mut started = false;
    for ch in text.chars() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (None, '"' | '\'') => {
                quote = Some(ch);
                started = true;
            }
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut cur));
                    started = false;
                }
            }
            (_, c) => {
                cur.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_unique() {
        let mut names: Vec<&str> = COMMANDS
            .iter()
            .flat_map(|c| c.aliases.iter().copied().chain([c.name]))
            .collect();
        let total = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), total);
        assert_eq!(find("undo").unwrap().name, "rewind");
    }

    #[test]
    fn tells_commands_from_paths() {
        assert_eq!(split_command("/mcp enable  x"), Some(("mcp", "enable  x")));
        assert_eq!(
            split_command("/flutter:dart-test"),
            Some(("flutter:dart-test", ""))
        );
        assert_eq!(split_command("/usr/bin is full"), None);
        assert_eq!(split_command("/etc/hosts"), None);
        assert_eq!(split_command("/ hello"), None);
        assert_eq!(split_command("hello"), None);
    }

    #[test]
    fn splits_quoted_arguments() {
        assert_eq!(
            split_args(r#"add "my server" npx ''"#),
            ["add", "my server", "npx", ""]
        );
    }
}
