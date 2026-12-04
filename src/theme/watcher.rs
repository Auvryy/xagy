use std::path::Path;

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use tokio::sync::mpsc::UnboundedSender;

/// Watches an accent/theme file on disk and sends a notification when it changes.
///
/// The underlying watcher is held only to keep it alive; dropping this stops watching.
pub struct AccentWatcher {
    _watcher: Option<RecommendedWatcher>,
}

impl AccentWatcher {
    /// Watches the parent directory of `target_file` so atomic write-and-rename updates
    /// from caelestia / matugen / pywal are reliably detected.
    pub fn start(target_file: &Path, tx: UnboundedSender<()>) -> Self {
        let watch_dir = target_file
            .parent()
            .filter(|p| p.exists())
            .map(Path::to_path_buf);

        let Some(dir) = watch_dir else {
            return Self { _watcher: None };
        };

        let target_name = target_file.file_name().map(|n| n.to_os_string());
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                let matches = target_name.as_ref().is_none_or(|name| {
                    ev.paths
                        .iter()
                        .any(|p| p.file_name().is_some_and(|f| f == name))
                });
                if matches {
                    let _ = tx.send(());
                }
            }
        })
        .ok()
        .and_then(|mut w| w.watch(&dir, RecursiveMode::NonRecursive).ok().map(|()| w));

        Self { _watcher: watcher }
    }
}
