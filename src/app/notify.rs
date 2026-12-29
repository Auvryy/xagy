//! Distinct, flexible desktop and terminal notifications when agy finishes or needs input.

use std::io::{self, Cursor, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use image::ImageFormat;

use crate::app::agy_data::{find_on_path, strip_ansi};
use crate::config::{NotificationConfig, NotificationMode};

const BASE_ICON_PNG: &[u8] = include_bytes!("../../assets/icon.png");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationKind {
    Done,
    Reply,
    Question,
    Permission,
    Error,
}

impl NotificationKind {
    pub fn tag(self) -> &'static str {
        match self {
            Self::Done => "done",
            Self::Reply => "reply",
            Self::Question => "question",
            Self::Permission => "permission",
            Self::Error => "error",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Done => "Done",
            Self::Reply => "Waiting for reply",
            Self::Question => "Question",
            Self::Permission => "Approval needed",
            Self::Error => "Error",
        }
    }

    pub fn is_critical(self) -> bool {
        matches!(self, Self::Question | Self::Permission | Self::Error)
    }

    pub fn urgency(self) -> &'static str {
        if self.is_critical() {
            "critical"
        } else {
            "normal"
        }
    }

    pub fn fallback_system_icon(self) -> &'static str {
        match self {
            Self::Done => "utilities-terminal",
            Self::Reply | Self::Question => "dialog-question",
            Self::Permission => "dialog-warning",
            Self::Error => "dialog-error",
        }
    }

    pub fn ring_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::Done => (74, 222, 128),
            Self::Reply => (56, 189, 248),
            Self::Question => (167, 139, 250),
            Self::Permission => (251, 191, 36),
            Self::Error => (248, 113, 113),
        }
    }

    pub fn category(self) -> &'static str {
        match self {
            Self::Done | Self::Reply | Self::Question => "im.received",
            Self::Permission => "device",
            Self::Error => "transfer.error",
        }
    }

    pub fn fallback_body(self) -> &'static str {
        match self {
            Self::Done => "Finished responding.",
            Self::Reply => "agy asked you a question in chat.",
            Self::Question => "agy is waiting for your choice.",
            Self::Permission => "agy needs approval to proceed.",
            Self::Error => "agy stopped with an error.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub kind: NotificationKind,
    pub title: String,
    pub body: String,
    pub session_title: String,
    pub workspace: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Osc94State {
    Hidden,
    Indeterminate,
    Paused,
    Error,
}

pub fn format_osc94(state: Osc94State) -> &'static str {
    match state {
        Osc94State::Hidden => "\x1b]9;4;0;0\x07",
        Osc94State::Indeterminate => "\x1b]9;4;3;0\x07",
        Osc94State::Paused => "\x1b]9;4;4;0\x07",
        Osc94State::Error => "\x1b]9;4;2;100\x07",
    }
}

pub fn osc94_enabled_with(
    override_env: Option<&str>,
    term_program: Option<&str>,
    wt_session: bool,
    kitty: bool,
    vte_version: Option<&str>,
    in_tmux: bool,
    in_screen: bool,
) -> bool {
    if let Some(raw) = override_env {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" | "no" => return false,
            "on" | "1" | "true" | "yes" => return true,
            _ => {}
        }
    }
    if in_screen && !in_tmux {
        return false;
    }
    if in_tmux {
        // Matches agy 1.6.1: tmux forwards OSC 9;4 when progressbar is enabled in terminal-features.
        return true;
    }
    if wt_session || kitty {
        return true;
    }
    if let Some(tp) = term_program {
        let lower = tp.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "ghostty"
                | "wezterm"
                | "iterm.app"
                | "foot"
                | "rio"
                | "contour"
                | "mintty"
                | "tabby"
                | "konsole"
        ) {
            return true;
        }
    }
    vte_version
        .and_then(|v| v.trim().parse::<u32>().ok())
        .is_some_and(|v| v >= 7900)
}

pub fn osc94_enabled() -> bool {
    let non_empty = |k: &str| std::env::var(k).is_ok_and(|v| !v.is_empty());
    osc94_enabled_with(
        std::env::var("AGY_CLI_OSC94").ok().as_deref(),
        std::env::var("TERM_PROGRAM").ok().as_deref(),
        non_empty("WT_SESSION"),
        non_empty("KITTY_WINDOW_ID"),
        std::env::var("VTE_VERSION").ok().as_deref(),
        non_empty("TMUX"),
        non_empty("STY"),
    )
}

pub fn desired_osc94_state(app: &crate::app::state::AppState) -> Osc94State {
    if app.needs_answer() {
        Osc94State::Paused
    } else if app.unseen_turn_error.is_some() {
        Osc94State::Error
    } else if app.connecting
        || app.streaming
        || app.tools.voice.is_some()
        || app.btw.as_ref().is_some_and(|b| !b.done)
        || app.shells.iter().any(|t| t.took.is_none())
    {
        Osc94State::Indeterminate
    } else {
        Osc94State::Hidden
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Osc7501BlockKind {
    Permission,
    Question,
}

impl Osc7501BlockKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Question => "question",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Osc7501Status {
    Clear,
    Idle,
    Working,
    Blocked {
        kind: Osc7501BlockKind,
        msg: Option<String>,
    },
    Done {
        msg: String,
    },
    Error {
        msg: String,
    },
}

pub fn osc7501_enabled_with(
    override_env: Option<&str>,
    term: Option<&str>,
    in_screen: bool,
    in_tmux: bool,
) -> bool {
    if let Some(raw) = override_env {
        match raw.trim().to_ascii_lowercase().as_str() {
            "off" | "0" | "false" | "no" => return false,
            "on" | "1" | "true" | "yes" => return true,
            _ => {}
        }
    }
    if term.is_some_and(|t| t.trim().eq_ignore_ascii_case("dumb")) {
        return false;
    }
    let term_screen = term.is_some_and(|t| t.trim().to_ascii_lowercase().starts_with("screen"));
    !(in_screen || term_screen) || in_tmux
}

pub fn osc7501_enabled() -> bool {
    if !io::stdout().is_terminal() {
        return false;
    }
    let non_empty = |k: &str| std::env::var(k).is_ok_and(|v| !v.is_empty());
    osc7501_enabled_with(
        std::env::var("AGY_CLI_OSC7501").ok().as_deref(),
        std::env::var("TERM").ok().as_deref(),
        non_empty("STY"),
        non_empty("TMUX"),
    )
}

pub fn format_osc7501(status: &Osc7501Status) -> String {
    match status {
        Osc7501Status::Clear => "\x1b]7501;state=clear:app=xagy\x1b\\".to_string(),
        Osc7501Status::Idle => "\x1b]7501;state=idle:app=xagy\x1b\\".to_string(),
        Osc7501Status::Working => "\x1b]7501;state=working:app=xagy\x1b\\".to_string(),
        Osc7501Status::Blocked { kind, msg } => {
            let mut out = format!("\x1b]7501;state=blocked:kind={}:app=xagy", kind.as_str());
            if let Some(m) = msg.as_deref() {
                let clean = sanitize_line(m, 120);
                if !clean.is_empty() {
                    out.push_str(":msg=");
                    out.push_str(&STANDARD.encode(clean.as_bytes()));
                }
            }
            out.push_str("\x1b\\");
            out
        }
        Osc7501Status::Done { msg } => {
            let clean = sanitize_line(msg, 120);
            let b64 = STANDARD.encode(
                if clean.is_empty() {
                    "Task complete"
                } else {
                    clean.as_str()
                }
                .as_bytes(),
            );
            format!("\x1b]7501;state=done:app=xagy:msg={b64}\x1b\\")
        }
        Osc7501Status::Error { msg } => {
            let clean = sanitize_line(msg, 120);
            let b64 = STANDARD.encode(
                if clean.is_empty() {
                    "Turn failed"
                } else {
                    clean.as_str()
                }
                .as_bytes(),
            );
            format!("\x1b]7501;state=error:app=xagy:msg={b64}\x1b\\")
        }
    }
}

pub fn desired_osc7501_status(app: &crate::app::state::AppState) -> Osc7501Status {
    if let Some(perm) = &app.pending_permission {
        let title = perm
            .tool_call
            .as_ref()
            .and_then(|tc| tc.title.as_deref())
            .unwrap_or("Approval needed");
        return Osc7501Status::Blocked {
            kind: Osc7501BlockKind::Permission,
            msg: Some(sanitize_line(title, 120)),
        };
    }
    if let Some(q) = &app.question {
        let title = q.request.message.as_str();
        return Osc7501Status::Blocked {
            kind: Osc7501BlockKind::Question,
            msg: (!title.trim().is_empty()).then(|| sanitize_line(title, 120)),
        };
    }
    if let Some(err) = &app.unseen_turn_error {
        return Osc7501Status::Error {
            msg: sanitize_line(err, 120),
        };
    }
    if app.connecting
        || app.streaming
        || app.tools.voice.is_some()
        || app.btw.as_ref().is_some_and(|b| !b.done)
        || app.shells.iter().any(|t| t.took.is_none())
    {
        return Osc7501Status::Working;
    }
    if let Some(done) = &app.last_done_preview {
        return Osc7501Status::Done { msg: done.clone() };
    }
    Osc7501Status::Idle
}

/// Format a crisp notification header: `xagy — Done` (or `xagy (project) — Done`).
/// Avoids dot separators (which collide with desktop shell timestamps like `· now`) and hides
/// redundant home directory or duplicate `xagy` folder names.
pub fn format_title(kind: NotificationKind, cwd: &str, home: Option<&Path>) -> String {
    let cwd_path = Path::new(cwd);
    let at_home = home.is_some_and(|h| cwd_path == h);
    let folder = (!at_home)
        .then(|| cwd_path.file_name().and_then(|s| s.to_str()))
        .flatten()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("xagy"));

    match folder {
        Some(name) => format!("xagy ({name}) — {}", kind.label()),
        None => format!("xagy — {}", kind.label()),
    }
}

pub fn icon_cache_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("xagy/icons"))
}

/// Render the embedded xagy badge icon with a subtle per-kind colored accent ring.
pub fn render_kind_icon_png(kind: NotificationKind) -> Vec<u8> {
    let Ok(dyn_img) = image::load_from_memory(BASE_ICON_PNG) else {
        return BASE_ICON_PNG.to_vec();
    };
    let mut rgba = dyn_img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let cx = (w as f32 - 1.0) * 0.5;
    let cy = (h as f32 - 1.0) * 0.5;
    let target = kind.ring_rgb();
    let bg_edge = (18.0_f32, 22.0_f32, 34.0_f32);

    for (x, y, px) in rgba.enumerate_pixels_mut() {
        let dist = ((x as f32 - cx).powi(2) + (y as f32 - cy).powi(2)).sqrt();
        if (54.5..=58.5).contains(&dist) && px[3] > 0 {
            let weight = (1.45 - (dist - 56.5).abs()).clamp(0.0, 1.0) * 0.92;
            px[0] = (bg_edge.0 * (1.0 - weight) + f32::from(target.0) * weight).round() as u8;
            px[1] = (bg_edge.1 * (1.0 - weight) + f32::from(target.1) * weight).round() as u8;
            px[2] = (bg_edge.2 * (1.0 - weight) + f32::from(target.2) * weight).round() as u8;
        }
    }

    let mut out = Vec::new();
    if rgba
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .is_ok()
    {
        out
    } else {
        BASE_ICON_PNG.to_vec()
    }
}

fn write_atomic_bytes(path: &Path, data: &[u8]) -> bool {
    if let Some(parent) = path.parent()
        && std::fs::create_dir_all(parent).is_err()
    {
        return false;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&tmp, data).is_ok() {
        if std::fs::rename(&tmp, path).is_ok() {
            return true;
        }
        let _ = std::fs::remove_file(&tmp);
    }
    false
}

/// Resolve the `--icon` value: custom string/path, `"default"` system icon, or cached xagy badge.
pub fn resolve_icon(kind: NotificationKind, configured: &str, cache_root: Option<&Path>) -> String {
    let trimmed = configured.trim();
    if trimmed.eq_ignore_ascii_case("default") {
        return kind.fallback_system_icon().to_string();
    }
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    if let Some(root) = cache_root {
        let path = root.join(format!("xagy-{}-v1.png", kind.tag()));
        if path.is_file() || write_atomic_bytes(&path, &render_kind_icon_png(kind)) {
            return path.to_string_lossy().into_owned();
        }
    }
    "xagy".to_string()
}

pub fn sanitize_line(text: &str, max_chars: usize) -> String {
    let stripped = strip_ansi(text);
    let mut out = String::with_capacity(stripped.len().min(max_chars));
    let mut last_space = true;
    for ch in stripped.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    let trimmed = out.trim();
    let count = trimmed.chars().count();
    if count <= max_chars {
        trimmed.to_string()
    } else if max_chars <= 1 {
        "…".to_string()
    } else {
        let head: String = trimmed.chars().take(max_chars - 1).collect();
        format!("{}…", head.trim_end())
    }
}

fn strip_html_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start + 4..].find("-->") {
            rest = &rest[start + 4 + end + 3..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn strip_markdown_links(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        if let Some(close_bracket) = after_open.find("](") {
            let label = &after_open[..close_bracket];
            let after_paren = &after_open[close_bracket + 2..];
            if let Some(close_paren) = after_paren.find(')') {
                out.push_str(label);
                rest = &after_paren[close_paren + 1..];
                continue;
            }
        }
        out.push('[');
        rest = after_open;
    }
    out.push_str(rest);
    out
}

fn is_bullet_line(s: &str) -> bool {
    if s.starts_with("- ") || s.starts_with("* ") || s.starts_with("• ") {
        return true;
    }
    let digits = s.bytes().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && s[digits..].starts_with(". ")
}

fn clean_markdown_line(line: &str) -> (String, bool, bool) {
    let mut s = line.trim();
    let is_heading = s.starts_with('#');
    if is_heading {
        s = s.trim_start_matches('#').trim();
    }
    if let Some(rest) = s.strip_prefix("> ") {
        s = rest.trim();
    }
    let is_bullet = is_bullet_line(s);
    if is_bullet {
        if let Some(rest) = s
            .strip_prefix("- ")
            .or_else(|| s.strip_prefix("* "))
            .or_else(|| s.strip_prefix("• "))
        {
            s = rest.trim();
        } else if let Some(dot) = s.find(". ") {
            s = s[dot + 2..].trim();
        }
    }
    let unlinked = strip_markdown_links(s).replace(['*', '`'], "");
    (unlinked.trim().to_string(), is_heading, is_bullet)
}

/// Inspect the last assistant markdown response to distinguish a finished reply from a trailing
/// conversational question waiting for the user's answer, preferring clean prose over paths/bullets.
pub fn extract_assistant_preview(markdown: &str) -> (NotificationKind, String) {
    let cleaned_md = strip_html_comments(markdown);
    let mut lines = Vec::new();
    let mut in_code = false;
    for raw_line in cleaned_md.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        let (cleaned, is_heading, is_bullet) = clean_markdown_line(trimmed);
        if !cleaned.is_empty() && !cleaned.chars().all(|c| matches!(c, '-' | '_' | '=')) {
            lines.push((cleaned, is_heading, is_bullet));
        }
    }

    if let Some((last, _, _)) = lines.iter().rev().find(|(_, is_hdr, _)| !*is_hdr) {
        let core = last.trim_end_matches(['"', '\'', ')', ']', ' ', '_', '*']);
        if core.ends_with('?') || core.ends_with('？') {
            return (NotificationKind::Reply, sanitize_line(last, 120));
        }
    }

    if let Some((lead, _, _)) = lines
        .iter()
        .find(|(_, is_hdr, is_bul)| !*is_hdr && !*is_bul)
        .or_else(|| lines.iter().find(|(_, is_hdr, _)| !*is_hdr))
        .or_else(|| lines.first())
    {
        return (NotificationKind::Done, sanitize_line(lead, 120));
    }

    let fallback = sanitize_line(&cleaned_md, 120);
    if fallback.is_empty() {
        (
            NotificationKind::Done,
            NotificationKind::Done.fallback_body().to_string(),
        )
    } else {
        (NotificationKind::Done, fallback)
    }
}

fn clean_osc(text: &str) -> String {
    sanitize_line(text, 200)
        .replace(';', ":")
        .replace(['\x1b', '\x07'], "")
}

/// Build an OSC 99 (Kitty) or OSC 9 terminal notification escape sequence.
pub fn format_osc(n: &Notification, preview: bool, kitty: bool) -> String {
    let body = if preview && !n.body.trim().is_empty() {
        n.body.as_str()
    } else {
        n.kind.fallback_body()
    };
    let title = clean_osc(&n.title);
    let body = clean_osc(body);
    if kitty {
        let u = if n.kind.is_critical() { '2' } else { '1' };
        let tag = n.kind.tag();
        format!(
            "\x1b]99;i=xagy-{tag}:d=0:p=title:u={u};{title}\x1b\\\x1b]99;i=xagy-{tag}:d=1:p=body;{body}\x1b\\"
        )
    } else {
        format!("\x1b]9;{title} — {body}\x07")
    }
}

fn desktop_notifier_available() -> bool {
    if cfg!(target_os = "macos") {
        return true;
    }
    if cfg!(target_os = "linux") {
        let has_display =
            std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
        return has_display && find_on_path("notify-send").is_some();
    }
    false
}

fn spawn_desktop_notification(n: &Notification, body: &str, configured_icon: &str) {
    let kind = n.kind;
    let title = sanitize_line(&n.title, 100);
    let body = sanitize_line(body, 200);
    let urgency = kind.urgency();
    let category = kind.category();
    let sync_hint = format!("string:x-canonical-private-synchronous:xagy-{}", kind.tag());
    let critical = kind.is_critical();
    let configured_icon = configured_icon.to_string();

    std::thread::spawn(move || {
        #[cfg(target_os = "macos")]
        {
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "display notification \"{}\" with title \"{}\"",
                esc(&body),
                esc(&title)
            );
            let _ = Command::new("osascript")
                .args(["-e", &script])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            let _ = (&configured_icon, urgency, category, sync_hint, critical);
        }
        #[cfg(not(target_os = "macos"))]
        {
            let icon = resolve_icon(kind, &configured_icon, icon_cache_root().as_deref());
            let mut cmd = Command::new("notify-send");
            cmd.args([
                "--app-name=xagy",
                &format!("--urgency={urgency}"),
                &format!("--icon={icon}"),
                &format!("--category={category}"),
                &format!("--hint={sync_hint}"),
            ]);
            if !critical {
                cmd.arg("--expire-time=6500");
            }
            cmd.arg(&title)
                .arg(&body)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            let _ = cmd.status();
        }
    });
}

fn spawn_custom_command(n: &Notification, body: &str, command: &str) {
    let shell_cmd = command.trim().to_string();
    if shell_cmd.is_empty() {
        return;
    }
    let kind = n.kind.tag().to_string();
    let title = n.title.clone();
    let body = body.to_string();
    let urgency = n.kind.urgency().to_string();
    let workspace = n.workspace.clone();
    let session = n.session_title.clone();

    std::thread::spawn(move || {
        let mut cmd = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", &shell_cmd]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", &shell_cmd]);
            c
        };
        let _ = cmd
            .env("XAGY_NOTIFY_KIND", kind)
            .env("XAGY_NOTIFY_TITLE", title)
            .env("XAGY_NOTIFY_BODY", body)
            .env("XAGY_NOTIFY_URGENCY", urgency)
            .env("XAGY_NOTIFY_WORKSPACE", workspace)
            .env("XAGY_NOTIFY_SESSION", session)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    });
}

/// Deliver a notification according to `[notifications]` settings.
pub fn deliver(n: &Notification, cfg: &NotificationConfig, kitty_graphics: bool) {
    if cfg.mode == NotificationMode::Off || !io::stdout().is_terminal() {
        return;
    }
    let body = if cfg.preview && !n.body.trim().is_empty() {
        n.body.as_str()
    } else {
        n.kind.fallback_body()
    };

    let use_desktop = match cfg.mode {
        NotificationMode::Desktop => true,
        NotificationMode::Auto => desktop_notifier_available(),
        NotificationMode::Terminal | NotificationMode::Bell | NotificationMode::Off => false,
    };

    match cfg.mode {
        NotificationMode::Off => return,
        NotificationMode::Bell => {
            let _ = io::stdout().write_all(b"\x07");
            let _ = io::stdout().flush();
        }
        NotificationMode::Desktop | NotificationMode::Terminal | NotificationMode::Auto => {
            if use_desktop {
                spawn_desktop_notification(n, body, &cfg.icon);
                if cfg.bell {
                    let _ = io::stdout().write_all(b"\x07");
                    let _ = io::stdout().flush();
                }
            } else {
                let seq = format_osc(n, cfg.preview, kitty_graphics);
                let mut stdout = io::stdout();
                if cfg.bell {
                    let _ = stdout.write_all(b"\x07");
                }
                let _ = stdout.write_all(seq.as_bytes());
                let _ = stdout.flush();
            }
        }
    }

    if !cfg.command.trim().is_empty() {
        spawn_custom_command(n, body, &cfg.command);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_clean_titles_and_strips_links_and_html_comments() {
        let home = Path::new("/tmp/testhome");
        assert_eq!(
            format_title(NotificationKind::Done, "/tmp/testhome", Some(home)),
            "xagy — Done"
        );
        assert_eq!(
            format_title(NotificationKind::Done, "/tmp/testhome/xagy", Some(home)),
            "xagy — Done"
        );
        assert_eq!(
            format_title(
                NotificationKind::Permission,
                "/tmp/testhome/my-api",
                Some(home)
            ),
            "xagy (my-api) — Approval needed"
        );
        assert!(!format_title(NotificationKind::Done, "/tmp/demo", Some(home)).contains('·'));

        let (kind, body) = extract_assistant_preview(
            "Updated notifications with the xagy icon.\n\n### Verification\n- [notify.rs](file:///tmp/notify.rs): `cargo test` passed\n<!-- GOAL_COMPLETE -->",
        );
        assert_eq!(kind, NotificationKind::Done);
        assert_eq!(body, "Updated notifications with the xagy icon.");

        let (kind2, body2) = extract_assistant_preview(
            "I see two options for persistence.\n\nWould you like me to keep **global** or **per-folder** cache?",
        );
        assert_eq!(kind2, NotificationKind::Reply);
        assert_eq!(
            body2,
            "Would you like me to keep global or per-folder cache?"
        );
    }

    #[test]
    fn renders_embedded_icons_and_respects_overrides() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_icon_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let done_png = render_kind_icon_png(NotificationKind::Done);
        let decoded = image::load_from_memory(&done_png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (128, 128));

        assert_eq!(
            resolve_icon(NotificationKind::Question, "default", Some(&dir)),
            "dialog-question"
        );
        assert_eq!(
            resolve_icon(NotificationKind::Done, "/custom/logo.png", Some(&dir)),
            "/custom/logo.png"
        );

        let cached_path = resolve_icon(NotificationKind::Permission, "", Some(&dir));
        assert!(cached_path.ends_with("xagy-permission-v1.png"));
        assert!(Path::new(&cached_path).is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn formats_kitty_osc99_and_osc9_and_strips_controls() {
        let n = Notification {
            kind: NotificationKind::Permission,
            title: "xagy (demo) — Approval needed".to_string(),
            body: "\x1b[31mRun rm; -rf\x07\nnext".to_string(),
            session_title: "Test".to_string(),
            workspace: "/tmp/demo".to_string(),
        };

        let kitty = format_osc(&n, true, true);
        assert!(kitty.starts_with("\x1b]99;i=xagy-permission:d=0:p=title:u=2;"));
        assert!(kitty.contains(";xagy (demo) — Approval needed\x1b\\"));
        assert!(kitty.contains("d=1:p=body;Run rm: -rf next\x1b\\"));
        assert!(!kitty.contains('\x07'));

        let hidden = format_osc(&n, false, true);
        assert!(hidden.contains("d=1:p=body;agy needs approval to proceed."));

        let osc9 = format_osc(&n, true, false);
        assert!(osc9.starts_with("\x1b]9;xagy (demo) — Approval needed — Run rm: -rf next\x07"));
    }

    #[test]
    fn detects_osc94_terminals_tmux_screen_and_overrides() {
        assert_eq!(format_osc94(Osc94State::Hidden), "\x1b]9;4;0;0\x07");
        assert_eq!(format_osc94(Osc94State::Indeterminate), "\x1b]9;4;3;0\x07");
        assert_eq!(format_osc94(Osc94State::Paused), "\x1b]9;4;4;0\x07");
        assert_eq!(format_osc94(Osc94State::Error), "\x1b]9;4;2;100\x07");

        // Overrides always win
        assert!(osc94_enabled_with(
            Some("on"),
            None,
            false,
            false,
            None,
            false,
            true
        ));
        assert!(!osc94_enabled_with(
            Some("off"),
            Some("ghostty"),
            true,
            true,
            Some("8000"),
            true,
            false
        ));

        // tmux enabled by default (agy 1.6.1); GNU screen suppressed unless overridden
        assert!(osc94_enabled_with(
            None, None, false, false, None, true, false
        ));
        assert!(!osc94_enabled_with(
            None,
            Some("ghostty"),
            false,
            false,
            None,
            false,
            true
        ));

        // Terminal detection
        assert!(osc94_enabled_with(
            None,
            Some("WezTerm"),
            false,
            false,
            None,
            false,
            false
        ));
        assert!(osc94_enabled_with(
            None, None, true, false, None, false, false
        ));
        assert!(osc94_enabled_with(
            None, None, false, true, None, false, false
        ));
        assert!(osc94_enabled_with(
            None,
            None,
            false,
            false,
            Some("7900"),
            false,
            false
        ));
        assert!(!osc94_enabled_with(
            None,
            Some("Apple_Terminal"),
            false,
            false,
            Some("7800"),
            false,
            false
        ));
    }

    #[test]
    fn formats_osc7501_states_and_honors_overrides() {
        assert_eq!(
            format_osc7501(&Osc7501Status::Clear),
            "\x1b]7501;state=clear:app=xagy\x1b\\"
        );
        assert_eq!(
            format_osc7501(&Osc7501Status::Idle),
            "\x1b]7501;state=idle:app=xagy\x1b\\"
        );
        assert_eq!(
            format_osc7501(&Osc7501Status::Working),
            "\x1b]7501;state=working:app=xagy\x1b\\"
        );
        let blocked = format_osc7501(&Osc7501Status::Blocked {
            kind: Osc7501BlockKind::Permission,
            msg: Some("Run tests".to_string()),
        });
        assert_eq!(
            blocked,
            format!(
                "\x1b]7501;state=blocked:kind=permission:app=xagy:msg={}\x1b\\",
                STANDARD.encode("Run tests")
            )
        );
        let done = format_osc7501(&Osc7501Status::Done {
            msg: "All checks green".to_string(),
        });
        assert_eq!(
            done,
            format!(
                "\x1b]7501;state=done:app=xagy:msg={}\x1b\\",
                STANDARD.encode("All checks green")
            )
        );
        let err = format_osc7501(&Osc7501Status::Error {
            msg: "\x1b[31mboom\nline2".to_string(),
        });
        assert_eq!(
            err,
            format!(
                "\x1b]7501;state=error:app=xagy:msg={}\x1b\\",
                STANDARD.encode("boom line2")
            )
        );

        let blocked_blank = format_osc7501(&Osc7501Status::Blocked {
            kind: Osc7501BlockKind::Question,
            msg: Some("   \x1b[31m".to_string()),
        });
        assert_eq!(
            blocked_blank,
            "\x1b]7501;state=blocked:kind=question:app=xagy\x1b\\"
        );

        assert!(osc7501_enabled_with(Some("on"), Some("dumb"), true, false));
        assert!(!osc7501_enabled_with(
            Some("off"),
            Some("xterm-kitty"),
            false,
            true
        ));
        assert!(!osc7501_enabled_with(None, Some("dumb"), false, false));
        assert!(!osc7501_enabled_with(
            None,
            Some("screen-256color"),
            false,
            false
        ));
        assert!(!osc7501_enabled_with(None, Some("screen"), true, false));
        assert!(osc7501_enabled_with(None, Some("tmux"), true, true));

        let mut app =
            crate::app::state::AppState::new(crate::config::Config::default(), "/tmp".to_string());
        app.connecting = true;
        assert_eq!(desired_osc94_state(&app), Osc94State::Indeterminate);
        assert_eq!(desired_osc7501_status(&app), Osc7501Status::Working);
        app.connecting = false;
        app.unseen_turn_error = Some("failed".to_string());
        // Error takes priority over background activity in BOTH OSC 9;4 and OSC 7501.
        app.streaming = true;
        assert_eq!(desired_osc94_state(&app), Osc94State::Error);
        assert_eq!(
            desired_osc7501_status(&app),
            Osc7501Status::Error {
                msg: "failed".to_string()
            }
        );
        app.streaming = false;
        app.unseen_turn_error = None;
        app.last_done_preview = Some("Done!".to_string());
        assert_eq!(
            desired_osc7501_status(&app),
            Osc7501Status::Done {
                msg: "Done!".to_string()
            }
        );
    }
}
