//! `!commands`: they run in the background, several at once, and can be stopped with all the
//! programs they started.

use std::process::Stdio;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt};

use crate::app::agy_data::strip_ansi;

/// Printed after a command, followed by the folder the shell ended up in and `END`.
const CWD_MARK: &str = "\u{1e}xagy-cwd:";
#[cfg(not(windows))]
const END: &str = "\u{1e}";
/// Older output is dropped.
const MAX_OUTPUT: usize = 1024 * 1024;

#[cfg(windows)]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("cmd");
    // `arg` would escape the quotes inside the command. /S removes only the outer ones.
    c.raw_arg(format!("/S /C \"{command} && echo {CWD_MARK}&& cd\""));
    c
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new("sh");
    // On its own line, so a mistake in the command does not stop it. The exit code stays.
    let mark = format!("trap 'printf \"{CWD_MARK}%s{END}\" \"$PWD\"' EXIT\n{command}");
    c.args(["-c", &mark]);
    // A session of its own: programs that ask for a password fail at once instead of reading
    // xagy's keys, and everything the command starts can be stopped together.
    // SAFETY: setsid only changes the new process and may be called between fork and exec.
    #[allow(unsafe_code)]
    unsafe {
        c.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    c
}

#[derive(Debug, Clone)]
pub struct ShellResult {
    pub output: String,
    pub ok: bool,
    /// Folder the shell was in at the end, for `cd`.
    pub cwd: Option<String>,
}

/// What a command printed so far. The command writes to it while xagy reads it.
#[derive(Debug, Clone, Default)]
pub struct Output(Arc<Mutex<Vec<u8>>>);

impl Output {
    fn push(&self, bytes: &[u8]) {
        let mut all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        all.extend_from_slice(bytes);
        if all.len() > MAX_OUTPUT + MAX_OUTPUT / 4 {
            let cut = all.len() - MAX_OUTPUT;
            let line = all[cut..].iter().position(|b| *b == b'\n');
            all.drain(..cut + line.map_or(0, |i| i + 1));
        }
    }

    /// The text, and the folder at the end if the command is done.
    fn split(&self) -> (String, Option<String>) {
        let all = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let text = String::from_utf8_lossy(&all).into_owned();
        drop(all);
        let Some(at) = text.rfind(CWD_MARK) else {
            return (strip_ansi(text.trim_end()), None);
        };
        let rest = &text[at + CWD_MARK.len()..];
        let rest = rest.trim_start_matches([' ', '\r', '\n']);
        let end = rest.find(['\u{1e}', '\r']).unwrap_or(rest.len());
        let cwd = rest[..end].trim_end_matches('\n').to_string();
        // Errors can arrive after the mark
        let after = rest[end..].trim_start_matches(['\u{1e}', '\r', '\n']);
        let text = format!("{}{after}", &text[..at]);
        let is_dir = std::path::Path::new(&cwd).is_dir();
        (strip_ansi(text.trim_end()), is_dir.then_some(cwd))
    }

    pub fn text(&self) -> String {
        self.split().0
    }

    /// How much was written, to see if there is something new.
    pub fn len(&self) -> usize {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[derive(Debug, Clone)]
pub struct ShellTask {
    pub id: u64,
    pub command: String,
    pub cwd: String,
    pub started: Instant,
    pub output: Output,
    pub pid: Option<u32>,
    /// How long it took, once it is done.
    pub took: Option<Duration>,
    pub ok: bool,
    pub stopped: bool,
    pub backgrounded: bool,
}

async fn copy(from: Option<impl AsyncRead + Unpin>, to: Output) {
    let Some(mut from) = from else { return };
    let mut buf = [0u8; 8192];
    while let Ok(n @ 1..) = from.read(&mut buf).await {
        to.push(&buf[..n]);
    }
}

/// A command that was started.
pub struct Running {
    child: tokio::process::Child,
    readers: tokio::task::JoinHandle<((), ())>,
    output: Output,
}

/// Start a command in `cwd`. `previous` is where `cd -` goes.
pub fn start(
    command: &str,
    cwd: &str,
    previous: Option<&str>,
    output: &Output,
) -> std::io::Result<Running> {
    let mut cmd = shell_command(command);
    cmd.current_dir(cwd)
        .env("PWD", cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = previous {
        cmd.env("OLDPWD", dir);
    }
    let mut child = cmd.spawn()?;
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let readers = tokio::spawn(futures::future::join(
        copy(out, output.clone()),
        copy(err, output.clone()),
    ));
    Ok(Running {
        child,
        readers,
        output: output.clone(),
    })
}

impl Running {
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }

    pub async fn finish(mut self) -> ShellResult {
        let status = self.child.wait().await;
        // A program left in the background (`server &`) keeps the pipes open. Do not wait for it.
        // The folder is printed last, so then everything has arrived.
        let mut ended = None;
        for _ in 0..300 {
            let wait = Duration::from_millis(10);
            if tokio::time::timeout(wait, &mut self.readers).await.is_ok() {
                break;
            }
            if ended.is_none() && self.output.split().1.is_some() {
                ended = Some(Instant::now());
            }
            if ended.is_some_and(|t: Instant| t.elapsed() > Duration::from_millis(100)) {
                break;
            }
        }
        let (output, cwd) = self.output.split();
        ShellResult {
            output,
            ok: status.is_ok_and(|s| s.success()),
            cwd,
        }
    }
}

/// Run a command to its end. Stops it after two minutes.
pub async fn run_shell(command: &str, cwd: &str, previous: Option<&str>) -> ShellResult {
    let failed = |output: String| ShellResult {
        output,
        ok: false,
        cwd: None,
    };
    let output = Output::default();
    let running = match start(command, cwd, previous, &output) {
        Ok(running) => running,
        Err(e) => return failed(e.to_string()),
    };
    let pid = running.pid();
    match tokio::time::timeout(Duration::from_secs(120), running.finish()).await {
        Ok(result) => result,
        Err(_) => {
            stop(pid);
            failed("Stopped after 2 minutes".to_string())
        }
    }
}

/// Stop a command and everything it started. First politely.
pub fn stop(pid: Option<u32>) {
    let Some(pid) = pid else { return };
    #[cfg(unix)]
    {
        let Ok(group) = i32::try_from(pid) else {
            return;
        };
        let signal = move |signal| {
            // SAFETY: plain system call. The group is the session that `shell_command` made.
            #[allow(unsafe_code)]
            unsafe {
                libc::kill(-group, signal) == 0
            }
        };
        if signal(libc::SIGTERM) {
            std::thread::spawn(move || {
                for _ in 0..20 {
                    std::thread::sleep(Duration::from_millis(100));
                    if !signal(0) {
                        return;
                    }
                }
                signal(libc::SIGKILL);
            });
        }
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/T", "/F", "/PID", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Open a link in the browser. False if there is no way to do it here.
pub fn open_link(link: &str) -> bool {
    use std::process::{Command, Stdio};
    let has_screen = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
    let mut command = if cfg!(target_os = "macos") {
        Command::new("open")
    } else if cfg!(windows) {
        let mut c = Command::new("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else if has_screen("WAYLAND_DISPLAY") || has_screen("DISPLAY") {
        Command::new("xdg-open")
    } else if has_screen("WSL_DISTRO_NAME") {
        Command::new("wslview")
    } else {
        return false;
    };
    command
        .arg(link)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    std::thread::spawn(move || child.wait());
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> String {
        std::env::temp_dir().to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn runs_shell_commands() {
        let dir = temp();
        let res = run_shell("echo hi", &dir, None).await;
        assert_eq!((res.output.as_str(), res.ok), ("hi", true));
        assert!(!run_shell("exit 3", &dir, None).await.ok);
        assert!(!run_shell("(", &dir, None).await.ok);
        let res = run_shell("cd .. && echo moved", &dir, None).await;
        assert_eq!(res.output, "moved");
        assert!(res.cwd.is_some_and(|c| c != dir));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn stops_a_command_with_its_children() {
        let out = Output::default();
        let began = Instant::now();
        let running = start("echo begin; sleep 30 & sleep 30", &temp(), None, &out).unwrap();
        while !out.text().contains("begin") {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let pid = running.pid();
        stop(pid);
        let res = running.finish().await;
        assert!(!res.ok && res.output.starts_with("begin"));
        assert!(began.elapsed() < Duration::from_secs(10));
        // The whole group is gone
        let group = format!("kill -0 -{}", pid.unwrap());
        let mut left = true;
        for _ in 0..200 {
            left = run_shell(&group, &temp(), None).await.ok;
            if !left {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(!left);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn does_not_wait_for_a_program_left_in_the_background() {
        let began = Instant::now();
        let res = run_shell("sleep 20 & echo started $!", &temp(), None).await;
        assert!(res.ok && began.elapsed() < Duration::from_secs(5));
        let pid = res.output.rsplit(' ').next().unwrap().to_string();
        assert!(run_shell(&format!("kill {pid}"), &temp(), None).await.ok);
    }

    #[test]
    fn old_output_is_dropped() {
        let out = Output::default();
        for i in 0..40_000 {
            out.push(format!("line number {i} with some text behind it\n").as_bytes());
        }
        assert!(out.len() <= MAX_OUTPUT + MAX_OUTPUT / 4);
        assert!(out.text().starts_with("line number"));
        assert!(out.text().ends_with("39999 with some text behind it"));
    }
}
