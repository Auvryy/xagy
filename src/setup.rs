//! Signing in and finding problems, in the plain terminal before or between xagy's own screens.

use std::io::{self, IsTerminal, Write};
use std::path::Path;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use tokio::sync::mpsc;

use crate::acp::protocol::{AuthMethod, InitializeResult, is_sign_in_error};
use crate::acp::{AcpBackend, StdioAcpBackend};
use crate::app::agy_data::{find_on_path, resolve_command};
use crate::app::agy_settings::read_settings;
use crate::app::models::agy_settings_path;
use crate::app::run_command::delete_unused_sessions;
use crate::config::{BackendConfig, Config};
use crate::ui::clipboard::supports_kitty_graphics;

/// The agy version xagy was last checked against.
pub const TESTED_AGY: &str = "1.6.4";
const START_TIMEOUT: Duration = Duration::from_secs(45);

pub fn install_hint() -> &'static str {
    if cfg!(windows) {
        "Install agy in PowerShell:\n  irm https://antigravity.google/cli/install.ps1 | iex"
    } else {
        "Install agy:\n  curl -fsSL https://antigravity.google/cli/install.sh | bash"
    }
}

/// Check that the configured backend program exists on PATH.
pub fn check_command(cfg: &BackendConfig) -> Result<std::path::PathBuf> {
    let program = resolve_command(&cfg.command);
    if find_on_path(&program.to_string_lossy()).is_none() {
        let hint = if cfg.command == "agy" {
            install_hint().to_string()
        } else {
            "Check [backend] command in the xagy config, or --backend-cmd.".to_string()
        };
        bail!("`{}` was not found.\n\n{hint}", cfg.command);
    }
    Ok(program)
}

/// Start the agent and greet it, with an explanation if that fails.
pub async fn connect(
    cfg: &BackendConfig,
) -> Result<(
    StdioAcpBackend,
    InitializeResult,
    mpsc::UnboundedReceiver<crate::acp::BackendEvent>,
)> {
    check_command(cfg)?;
    let (tx, rx) = mpsc::unbounded_channel();
    let backend = StdioAcpBackend::spawn(cfg, tx).await?;
    let init = tokio::time::timeout(START_TIMEOUT, backend.initialize())
        .await
        .map_err(|_| anyhow!("`{}` started but does not answer.", cfg.command))?
        .with_context(|| {
            format!(
                "`{} {}` did not start. Your agy may be too old: run `agy update`.",
                cfg.command,
                cfg.args.join(" ")
            )
        })?;
    Ok((backend, init, rx))
}

fn ask(question: &str) -> Option<String> {
    print!("{question}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    match io::stdin().read_line(&mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => Some(line.trim().to_string()),
    }
}

/// Yes unless the user says no. No if nobody is there to answer.
fn ask_yes(question: &str) -> bool {
    io::stdin().is_terminal()
        && ask(&format!("{question} [Y/n] "))
            .is_some_and(|a| a.is_empty() || a.to_ascii_lowercase().starts_with('y'))
}

async fn signed_in(backend: &StdioAcpBackend) -> Result<()> {
    let cwd = std::env::current_dir().unwrap_or_default();
    let session = tokio::time::timeout(START_TIMEOUT, backend.new_session(&cwd.to_string_lossy()))
        .await
        .map_err(|_| anyhow!("agy does not answer"))??;
    drop(session);
    delete_unused_sessions(backend, None).await;
    Ok(())
}

/// True when `cfg` launches the native `agy` CLI (rather than a custom ACP backend).
pub fn is_agy_backend(cfg: &BackendConfig) -> bool {
    Path::new(&cfg.command)
        .file_stem()
        .and_then(|s| s.to_str())
        .is_some_and(|s| s.eq_ignore_ascii_case("agy"))
        && cfg.args.first().is_none_or(|a| a == "acp")
}

async fn run_agy_auth_probe(cfg: &BackendConfig, args: &[&str]) -> Option<std::process::Output> {
    if !is_agy_backend(cfg) {
        return None;
    }
    let out = tokio::process::Command::new(resolve_command(&cfg.command))
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .ok()?;
    let stderr_l = String::from_utf8_lossy(&out.stderr).to_ascii_lowercase();
    if !out.status.success()
        && (stderr_l.contains("unknown flag")
            || stderr_l.contains("flag provided but not defined")
            || stderr_l.contains("unknown command"))
    {
        return None;
    }
    Some(out)
}

/// Check whether the user is signed in, preferring native `agy login --status`.
pub async fn login_status(cfg: &BackendConfig) -> Result<bool> {
    if let Some(out) = run_agy_auth_probe(cfg, &["login", "--status"]).await {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        if !stdout.trim().is_empty() {
            print!("{stdout}");
        } else if !stderr.trim().is_empty() {
            eprint!("{stderr}");
        }
        return Ok(out.status.success());
    }
    let (backend, _, _rx) = connect(cfg).await?;
    match signed_in(&backend).await {
        Ok(()) => {
            println!("Signed in.");
            Ok(true)
        }
        Err(e) if is_sign_in_error(&format!("{e:#}")) => {
            println!("Not signed in.");
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

/// Sign in using native `agy login` when available, or fall back to ACP auth methods.
pub async fn login(cfg: &BackendConfig) -> Result<()> {
    login_with_options(cfg, false).await
}

pub async fn login_with_options(cfg: &BackendConfig, no_browser: bool) -> Result<()> {
    if is_agy_backend(cfg) {
        let mut args = vec!["login"];
        if no_browser {
            args.push("--no-browser");
        }
        match tokio::process::Command::new(resolve_command(&cfg.command))
            .args(&args)
            .status()
            .await
        {
            Ok(status) if status.success() => return Ok(()),
            Ok(_) => bail!("Sign-in did not finish"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    login_acp(cfg, no_browser).await
}

/// Let the user pick one of the ways to sign in that the agent offers.
async fn login_acp(cfg: &BackendConfig, no_browser: bool) -> Result<()> {
    let (backend, init, _rx) = connect(cfg).await?;
    let mut methods = init.auth_methods;
    if methods.is_empty() {
        bail!("This agent offers no way to sign in from here. Run it once by itself.");
    }
    // Signing in from a terminal works everywhere, also over SSH
    methods.sort_by_key(|m| {
        if no_browser {
            m.kind.as_deref() != Some("terminal")
        } else {
            m.id != "oauth-personal" && m.kind.as_deref() != Some("terminal")
        }
    });

    println!("\nSign in to agy\n");
    for (i, m) in methods.iter().enumerate() {
        println!("  {}. {}", i + 1, m.name);
        if let Some(d) = &m.description {
            println!("     {d}");
        }
    }
    let method = loop {
        let Some(answer) = ask("\nNumber (Enter for 1, q to cancel): ") else {
            bail!("Not signed in");
        };
        if answer.eq_ignore_ascii_case("q") {
            bail!("Not signed in");
        }
        let pick = if answer.is_empty() {
            Ok(1)
        } else {
            answer.parse::<usize>()
        };
        match pick.ok().and_then(|n| methods.get(n.checked_sub(1)?)) {
            Some(m) => break m,
            None => println!("Type a number from 1 to {}.", methods.len()),
        }
    };
    sign_in_with(cfg, &backend, method).await?;
    drop(backend);

    // A fresh process, to see what the next start will see
    let (check, _, _rx) = connect(cfg).await?;
    signed_in(&check).await.context("Still not signed in")?;
    println!("\n✓ Signed in\n");
    Ok(())
}

async fn sign_in_with(
    cfg: &BackendConfig,
    backend: &StdioAcpBackend,
    method: &AuthMethod,
) -> Result<()> {
    if method.kind.as_deref() == Some("terminal") {
        let status = tokio::process::Command::new(resolve_command(&cfg.command))
            .args(&cfg.args)
            .args(&method.args)
            .status()
            .await?;
        if !status.success() {
            bail!("Sign-in did not finish");
        }
        return Ok(());
    }
    println!("\nFinish in your browser if one opens. Ctrl+C cancels.");
    tokio::select! {
        res = backend.authenticate(&method.id) => res.with_context(|| {
            "Sign-in failed. Over SSH or without a browser, choose \"Log in from the terminal\""
        }),
        _ = tokio::signal::ctrl_c() => bail!("Cancelled"),
    }
}

pub async fn logout(cfg: &BackendConfig) -> Result<()> {
    if let Some(out) = run_agy_auth_probe(cfg, &["logout"]).await
        && out.status.success()
    {
        return Ok(());
    }
    let (backend, _, _rx) = connect(cfg).await?;
    backend.logout().await
}

#[derive(Default)]
struct Report {
    problems: usize,
}

impl Report {
    fn ok(&self, what: &str, detail: &str) {
        println!("  ✓ {what:<14} {detail}");
    }
    fn note(&self, what: &str, detail: &str) {
        println!("  - {what:<14} {detail}");
    }
    fn bad(&mut self, what: &str, detail: &str, fix: &str) {
        self.problems += 1;
        println!("  ✗ {what:<14} {detail}");
        for line in fix.lines() {
            println!("      {line}");
        }
    }
}

fn version_parts(v: &str) -> Vec<u64> {
    v.trim()
        .split(['.', '-'])
        .map_while(|p| p.parse().ok())
        .collect()
}

/// Check everything xagy needs and say how to fix what is wrong. True if all is fine.
pub async fn doctor(cfg: &BackendConfig) -> bool {
    let mut r = Report::default();
    println!("\nxagy {}\n", env!("CARGO_PKG_VERSION"));

    check_config(&mut r);
    check_agy_settings(&mut r);

    match connect(cfg).await {
        Err(e) => {
            let text = format!("{e:#}");
            let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
            r.bad("agy", first, rest.trim());
        }
        Ok((backend, init, _rx)) => {
            let version = init
                .agent_info
                .as_ref()
                .and_then(|a| a.version.clone())
                .unwrap_or_default();
            let program = resolve_command(&cfg.command);
            r.ok("agy", &format!("{version} ({})", program.display()));
            if cfg.command == "agy" && find_on_path("agy").is_none() {
                r.note("PATH", "agy is not on your PATH, but xagy found it");
            }
            if version_parts(&version) > version_parts(TESTED_AGY) {
                r.note(
                    "version",
                    &format!("newer than {TESTED_AGY}, the last one tested. Usually fine."),
                );
            }
            let probe = run_agy_auth_probe(cfg, &["login", "--status"]).await;
            if let Some(out) = probe {
                if out.status.success() {
                    let stdout = String::from_utf8_lossy(&out.stdout);
                    let line = stdout
                        .lines()
                        .map(str::trim)
                        .find(|l| !l.is_empty())
                        .unwrap_or("signed in");
                    r.ok("account", line);
                } else {
                    r.bad("account", "not signed in", "Run: xagy login");
                    drop(backend);
                    if ask_yes("\n  Sign in now?") {
                        match login(cfg).await {
                            Ok(()) => r.problems -= 1,
                            Err(e) => println!("  {e:#}"),
                        }
                    }
                }
            } else {
                match signed_in(&backend).await {
                    Ok(()) => r.ok("account", "signed in"),
                    Err(e) if is_sign_in_error(&format!("{e:#}")) => {
                        r.bad("account", "not signed in", "Run: xagy login");
                        drop(backend);
                        if ask_yes("\n  Sign in now?") {
                            match login(cfg).await {
                                Ok(()) => r.problems -= 1,
                                Err(e) => println!("  {e:#}"),
                            }
                        }
                    }
                    Err(e) => r.bad(
                        "account",
                        &format!("{e:#}"),
                        "Check your internet connection, then run: agy update",
                    ),
                }
            }
        }
    }

    check_terminal(&mut r);
    if let Some(dir) = agy_settings_path().and_then(|p| Some(p.parent()?.join("log"))) {
        r.note("agy logs", &format!("{}", dir.join("acp-*.log").display()));
    }
    println!();
    match r.problems {
        0 => println!("Everything looks fine."),
        n => println!(
            "{n} problem{} found. More help: \
             https://github.com/Auvryy/xagy/blob/main/docs/troubleshooting.md",
            if n == 1 { "" } else { "s" }
        ),
    }
    r.problems == 0
}

/// Move a broken file out of the way, so it can still be repaired by hand.
fn set_aside(path: &Path) -> io::Result<std::path::PathBuf> {
    let mut n = 1;
    loop {
        let name = format!("{}.broken-{n}", path.display());
        let target = std::path::PathBuf::from(name);
        if !target.exists() {
            std::fs::rename(path, &target)?;
            return Ok(target);
        }
        n += 1;
    }
}

fn check_config(r: &mut Report) {
    let path = Config::config_path();
    if !path.exists() {
        r.ok("xagy config", "defaults (no file yet)");
        return;
    }
    let Err(e) = Config::load_from(&path) else {
        r.ok("xagy config", &path.display().to_string());
        return;
    };
    r.bad(
        "xagy config",
        &format!("{} cannot be read", path.display()),
        &format!("{e:#}"),
    );
    if ask_yes("\n  Move it aside and use the defaults?") {
        match set_aside(&path) {
            Ok(to) => {
                println!("  Moved to {}\n", to.display());
                r.problems -= 1;
            }
            Err(e) => println!("  Could not move it: {e}\n"),
        }
    }
}

fn check_agy_settings(r: &mut Report) {
    let Some(path) = agy_settings_path() else {
        return;
    };
    match read_settings(&path) {
        Ok(_) if !path.exists() => r.ok("agy settings", "defaults (no file yet)"),
        Ok(_) => r.ok("agy settings", &path.display().to_string()),
        Err(e) => r.bad(
            "agy settings",
            &e.to_string(),
            "Fix the file in an editor. xagy will not overwrite it.",
        ),
    }
}

fn check_terminal(r: &mut Report) {
    match crossterm::terminal::size() {
        Ok((w, h)) if w < 60 || h < 16 => r.bad(
            "terminal",
            &format!("{w}×{h} is very small"),
            "Use at least 80×24. The side panels need 96 columns.",
        ),
        Ok((w, h)) => r.ok("terminal", &format!("{w}×{h}")),
        Err(_) => r.note("terminal", "not a terminal"),
    }
    if supports_kitty_graphics() {
        r.ok("images", "full quality");
    } else {
        r.note(
            "images",
            "simple preview (Kitty, Ghostty or WezTerm show them fully)",
        );
    }
    if cfg!(any(windows, target_os = "macos")) {
        r.ok("clipboard", "system");
        return;
    }
    let tools = ["wl-paste", "xclip"];
    if let Some(tool) = tools.iter().find(|t| find_on_path(t).is_some()) {
        r.ok("clipboard", tool);
    } else if std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some()
    {
        r.bad(
            "clipboard",
            "Ctrl+V cannot read images",
            "Install wl-clipboard (Wayland) or xclip (X11).",
        );
    } else {
        r.note("clipboard", "no desktop here, so Ctrl+V cannot read images");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(version_parts("1.5.100") > version_parts("1.5.23"));
        assert!(version_parts("2.0.0-beta") > version_parts(TESTED_AGY));
        assert!(version_parts("") < version_parts(TESTED_AGY));
    }

    #[test]
    fn recognizes_native_agy_backend() {
        let mut cfg = BackendConfig::default();
        assert!(is_agy_backend(&cfg));
        cfg.command = "/usr/local/bin/agy".to_string();
        cfg.args = vec!["acp".to_string(), "--disable-telemetry".to_string()];
        assert!(is_agy_backend(&cfg));
        cfg.args = vec!["serve".to_string()];
        assert!(!is_agy_backend(&cfg));
        cfg.command = "custom-acp-agent".to_string();
        cfg.args = vec![];
        assert!(!is_agy_backend(&cfg));
    }
}
