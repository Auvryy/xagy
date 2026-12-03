use std::io::{self, Write};
use std::process::Stdio;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// Copy text to system clipboard using OSC 52 (works over SSH & in Kitty/modern terminals)
/// plus async fallback to `wl-copy` / `xclip` / `xsel`.
pub fn copy_to_clipboard(text: &str) {
    let encoded = STANDARD.encode(text.as_bytes());
    let osc52 = format!("\x1b]52;c;{encoded}\x07");
    let mut stdout = io::stdout();
    let _ = stdout.write_all(osc52.as_bytes());
    let _ = stdout.flush();

    let owned = text.to_string();
    std::thread::spawn(move || {
        for (cmd, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            if let Ok(mut child) = std::process::Command::new(cmd)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    let _ = stdin.write_all(owned.as_bytes());
                }
                let _ = child.wait();
                break;
            }
        }
    });
}
