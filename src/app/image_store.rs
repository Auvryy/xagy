//! Persists unsent pasted composer images and sent chat images across restarts and resumes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::ui::clipboard::{ImageAttachment, decode_image_attachment};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredImageEntry {
    id: usize,
    mime_type: String,
    file: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SessionImagesManifest {
    prompts: Vec<StoredPromptImages>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct StoredPromptImages {
    prompt_index: usize,
    images: Vec<StoredImageEntry>,
}

pub fn draft_images_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("xagy/draft_images"))
}

pub fn session_images_root() -> Option<PathBuf> {
    dirs::cache_dir().map(|c| c.join("xagy/session_images"))
}

/// Stable 64-bit FNV-1a directory key for a workspace path.
pub fn workspace_key(cwd: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in cwd.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn is_safe_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn is_plain_filename(name: &str) -> bool {
    !name.is_empty() && !name.contains('/') && !name.contains('\\') && !name.contains("..")
}

fn write_atomic(path: &Path, data: &[u8]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    if std::fs::write(&tmp, data).is_ok() {
        if std::fs::rename(&tmp, path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

pub fn save_draft_images(root: Option<&Path>, cwd: &str, images: &[ImageAttachment]) {
    let Some(root) = root else {
        return;
    };
    let dir = root.join(workspace_key(cwd));
    if images.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let mut entries = Vec::with_capacity(images.len());
    for (idx, img) in images.iter().enumerate() {
        if img.raw_bytes.is_empty() {
            continue;
        }
        let file = format!("img_{idx}.bin");
        if std::fs::write(dir.join(&file), &img.raw_bytes).is_ok() {
            entries.push(StoredImageEntry {
                id: img.id,
                mime_type: img.mime_type.clone(),
                file,
            });
        }
    }
    if entries.is_empty() {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    // Remove stale binary files left behind if fewer images remain than before
    if let Ok(read_dir) = std::fs::read_dir(&dir) {
        let keep: std::collections::HashSet<&str> =
            entries.iter().map(|e| e.file.as_str()).collect();
        for entry in read_dir.flatten() {
            let name = entry.file_name();
            let s = name.to_string_lossy();
            if s.starts_with("img_") && s.ends_with(".bin") && !keep.contains(s.as_ref()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if let Ok(json) = serde_json::to_vec(&entries) {
        write_atomic(&dir.join("manifest.json"), &json);
    }
}

pub fn load_draft_images(root: Option<&Path>, cwd: &str) -> Vec<ImageAttachment> {
    let Some(root) = root else {
        return Vec::new();
    };
    let dir = root.join(workspace_key(cwd));
    let Ok(raw) = std::fs::read_to_string(dir.join("manifest.json")) else {
        return Vec::new();
    };
    let Ok(entries) = serde_json::from_str::<Vec<StoredImageEntry>>(&raw) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(entries.len());
    for entry in entries {
        if !is_plain_filename(&entry.file) {
            continue;
        }
        let Ok(bytes) = std::fs::read(dir.join(&entry.file)) else {
            continue;
        };
        if let Ok(att) = decode_image_attachment(entry.id, bytes, Some(&entry.mime_type)) {
            out.push(att);
        }
    }
    out
}

pub fn save_session_prompt_images(
    root: Option<&Path>,
    session_id: &str,
    prompt_index: usize,
    images: &[ImageAttachment],
) {
    let Some(root) = root else {
        return;
    };
    if images.is_empty() || !is_safe_id(session_id) {
        return;
    }
    let dir = root.join(session_id);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let manifest_path = dir.join("manifest.json");
    let mut manifest: SessionImagesManifest = std::fs::read_to_string(&manifest_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let mut entries = Vec::with_capacity(images.len());
    for (idx, img) in images.iter().enumerate() {
        if img.raw_bytes.is_empty() {
            continue;
        }
        let file = format!("p{prompt_index}_{idx}.bin");
        if std::fs::write(dir.join(&file), &img.raw_bytes).is_ok() {
            entries.push(StoredImageEntry {
                id: img.id,
                mime_type: img.mime_type.clone(),
                file,
            });
        }
    }
    if entries.is_empty() {
        return;
    }
    manifest.prompts.retain(|p| p.prompt_index != prompt_index);
    manifest.prompts.push(StoredPromptImages {
        prompt_index,
        images: entries,
    });
    manifest.prompts.sort_by_key(|p| p.prompt_index);
    if let Ok(json) = serde_json::to_vec(&manifest) {
        write_atomic(&manifest_path, &json);
    }
}

pub fn load_session_images(
    root: Option<&Path>,
    session_id: &str,
) -> HashMap<usize, Vec<ImageAttachment>> {
    let Some(root) = root else {
        return HashMap::new();
    };
    if !is_safe_id(session_id) {
        return HashMap::new();
    }
    let dir = root.join(session_id);
    let Ok(raw) = std::fs::read_to_string(dir.join("manifest.json")) else {
        return HashMap::new();
    };
    let Ok(manifest) = serde_json::from_str::<SessionImagesManifest>(&raw) else {
        return HashMap::new();
    };
    let mut map = HashMap::new();
    for group in manifest.prompts {
        let mut decoded = Vec::new();
        for entry in group.images {
            if !is_plain_filename(&entry.file) {
                continue;
            }
            if let Ok(bytes) = std::fs::read(dir.join(&entry.file))
                && let Ok(att) = decode_image_attachment(entry.id, bytes, Some(&entry.mime_type))
            {
                decoded.push(att);
            }
        }
        if !decoded.is_empty() {
            map.insert(group.prompt_index, decoded);
        }
    }
    map
}

pub fn delete_session_images(root: Option<&Path>, ids: &[String]) {
    let Some(root) = root else {
        return;
    };
    for id in ids {
        if is_safe_id(id) {
            let _ = std::fs::remove_dir_all(root.join(id));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn sample_png() -> Vec<u8> {
        let img = image::RgbImage::from_fn(2, 2, |x, y| {
            image::Rgb([(x * 80) as u8, (y * 80) as u8, 220])
        });
        let mut bytes = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn draft_images_roundtrip_and_clear_removes_disk_files() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_draft_img_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let img1 = decode_image_attachment(1, sample_png(), None).unwrap();
        let img2 = decode_image_attachment(2, sample_png(), None).unwrap();

        save_draft_images(Some(&dir), "/tmp/ws-a", &[img1.clone(), img2.clone()]);
        let loaded = load_draft_images(Some(&dir), "/tmp/ws-a");
        assert_eq!(loaded.len(), 2);
        assert_eq!((loaded[0].id, loaded[1].id), (1, 2));
        assert!(load_draft_images(Some(&dir), "/tmp/ws-b").is_empty());

        // Shrink to 1 image -> removes stale img_1.bin
        save_draft_images(Some(&dir), "/tmp/ws-a", &[img2]);
        let shrunk = load_draft_images(Some(&dir), "/tmp/ws-a");
        assert_eq!(shrunk.len(), 1);
        assert_eq!(shrunk[0].id, 2);

        // Clear all -> removes workspace cache folder
        save_draft_images(Some(&dir), "/tmp/ws-a", &[]);
        assert!(load_draft_images(Some(&dir), "/tmp/ws-a").is_empty());
        assert!(!dir.join(workspace_key("/tmp/ws-a")).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_images_roundtrip_delete_and_reject_unsafe_ids() {
        let dir = std::env::temp_dir().join(format!(
            "xagy_session_img_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let img1 = decode_image_attachment(3, sample_png(), None).unwrap();
        let img2 = decode_image_attachment(4, sample_png(), None).unwrap();

        save_session_prompt_images(Some(&dir), "../escape", 1, std::slice::from_ref(&img1));
        assert!(!dir.exists());

        save_session_prompt_images(Some(&dir), "sess-123", 1, &[img1]);
        save_session_prompt_images(Some(&dir), "sess-123", 3, &[img2]);
        let loaded = load_session_images(Some(&dir), "sess-123");
        assert_eq!(loaded.get(&1).map(Vec::len), Some(1));
        assert_eq!(loaded.get(&1).unwrap()[0].id, 3);
        assert_eq!(loaded.get(&3).unwrap()[0].id, 4);

        delete_session_images(Some(&dir), &["../escape".into(), "sess-123".into()]);
        assert!(load_session_images(Some(&dir), "sess-123").is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
