use std::collections::HashMap;
use std::io::{self, Cursor, IsTerminal, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use image::ImageFormat;
use image::imageops::FilterType;
use ratatui::layout::Rect;

pub const OVERFLOW_TILE_PX_W: u32 = 320;
pub const OVERFLOW_TILE_PX_H: u32 = 160;
pub const MAX_MEDIA_BYTES: usize = 20 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Audio,
    Video,
    Pdf,
}

impl MediaKind {
    pub fn badge(self) -> &'static str {
        match self {
            Self::Image => "IMAGE",
            Self::Audio => "AUDIO",
            Self::Video => "VIDEO",
            Self::Pdf => "PDF",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MediaAttachment {
    pub id: usize,
    pub kind: MediaKind,
    pub name: String,
    pub mime_type: String,
    pub uri: String,
    pub bytes: Vec<u8>,
}

impl MediaAttachment {
    pub fn badge(&self) -> &'static str {
        match self.mime_type.as_str() {
            "image/heic" => "HEIC",
            "image/heif" => "HEIF",
            _ => self.kind.badge(),
        }
    }

    pub fn size_label(&self) -> String {
        let len = self.bytes.len();
        if len < 1024 {
            format!("{len} B")
        } else if len < 1024 * 1024 {
            format!("{:.0} KB", len as f64 / 1024.0)
        } else {
            format!("{:.1} MB", len as f64 / (1024.0 * 1024.0))
        }
    }
}

pub fn classify_media_extension(path: &Path) -> Option<(MediaKind, &'static str)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "heic" => Some((MediaKind::Image, "image/heic")),
        "heif" => Some((MediaKind::Image, "image/heif")),
        "wav" => Some((MediaKind::Audio, "audio/wav")),
        "mp3" => Some((MediaKind::Audio, "audio/mpeg")),
        "ogg" => Some((MediaKind::Audio, "audio/ogg")),
        "flac" => Some((MediaKind::Audio, "audio/flac")),
        "m4a" => Some((MediaKind::Audio, "audio/mp4")),
        "aac" => Some((MediaKind::Audio, "audio/aac")),
        "opus" => Some((MediaKind::Audio, "audio/opus")),
        "weba" => Some((MediaKind::Audio, "audio/webm")),
        "mp4" => Some((MediaKind::Video, "video/mp4")),
        "mov" => Some((MediaKind::Video, "video/quicktime")),
        "webm" => Some((MediaKind::Video, "video/webm")),
        "mkv" => Some((MediaKind::Video, "video/x-matroska")),
        "avi" => Some((MediaKind::Video, "video/x-msvideo")),
        "m4v" => Some((MediaKind::Video, "video/x-m4v")),
        "pdf" => Some((MediaKind::Pdf, "application/pdf")),
        _ => None,
    }
}

pub fn load_media_attachment(id: usize, path: &Path) -> Result<MediaAttachment, String> {
    let Some((kind, mime_type)) = classify_media_extension(path) else {
        return Err(format!(
            "Unsupported media extension: {}",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
        ));
    };
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Not a file: {}", path.display()));
    }
    if meta.len() > MAX_MEDIA_BYTES as u64 {
        return Err(format!(
            "{} is too large ({:.1} MB > 20 MB limit)",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("File"),
            meta.len() as f64 / (1024.0 * 1024.0)
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if bytes.len() > MAX_MEDIA_BYTES {
        return Err("Attachment exceeds 20 MB limit".to_string());
    }
    let canon = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let uri = crate::app::tools::uri_of_path(&canon.to_string_lossy());
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("attachment")
        .to_string();
    Ok(MediaAttachment {
        id,
        kind,
        name,
        mime_type: mime_type.to_string(),
        uri,
        bytes,
    })
}

pub fn load_image_from_path(id: usize, path: &Path) -> Result<ImageAttachment, String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    if !meta.is_file() {
        return Err(format!("Not a file: {}", path.display()));
    }
    if meta.len() > MAX_MEDIA_BYTES as u64 {
        return Err(format!(
            "{} is too large ({:.1} MB > 20 MB limit)",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("Image"),
            meta.len() as f64 / (1024.0 * 1024.0)
        ));
    }
    let mime_hint = path.extension().and_then(|e| e.to_str()).and_then(|ext| {
        match ext.to_ascii_lowercase().as_str() {
            "png" => Some("image/png"),
            "jpg" | "jpeg" => Some("image/jpeg"),
            "webp" => Some("image/webp"),
            "gif" => Some("image/gif"),
            "bmp" => Some("image/bmp"),
            _ => None,
        }
    });
    let bytes = std::fs::read(path).map_err(|e| format!("Cannot read {}: {e}", path.display()))?;
    decode_image_attachment(id, bytes, mime_hint).map_err(|_| {
        format!(
            "Unsupported attachment format for {} (supports images, audio, video, or PDF)",
            path.file_name().and_then(|n| n.to_str()).unwrap_or("file")
        )
    })
}

enum CmdOutput {
    Ok(Vec<u8>),
    TooLarge(Vec<u8>),
    Failed,
}

fn run_command_bounded(cmd: &str, args: &[&str], max_bytes: usize) -> CmdOutput {
    use std::io::Read;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    let Ok(mut child) = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return CmdOutput::Failed;
    };
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return CmdOutput::Failed;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    let (tx, rx) = mpsc::channel();
    let cap = (max_bytes.saturating_add(1)) as u64;
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(cap).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let remaining = deadline.saturating_duration_since(Instant::now());
    let Ok(mut bytes) = rx.recv_timeout(remaining) else {
        let _ = child.kill();
        let _ = child.wait();
        return CmdOutput::Failed;
    };
    if bytes.len() > max_bytes {
        bytes.truncate(max_bytes);
        let _ = child.kill();
        let _ = child.wait();
        return CmdOutput::TooLarge(bytes);
    }
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(left.min(Duration::from_millis(10)));
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    if status.is_some_and(|s| s.success()) {
        CmdOutput::Ok(bytes)
    } else {
        CmdOutput::Failed
    }
}

enum MimeRead<'a> {
    Found(&'a str, Vec<u8>),
    TooLarge,
    NotFound,
}

fn read_clipboard_mime_bytes<'a>(mime_types: &[&'a str], max_bytes: usize) -> MimeRead<'a> {
    if let CmdOutput::Ok(types_bytes) =
        run_command_bounded("wl-paste", &["--list-types"], 64 * 1024)
    {
        let types_str = String::from_utf8_lossy(&types_bytes);
        for &mime in mime_types {
            if types_str.lines().any(|l| l.trim() == mime) {
                match run_command_bounded("wl-paste", &["--no-newline", "--type", mime], max_bytes)
                {
                    CmdOutput::Ok(bytes) if !bytes.is_empty() => {
                        return MimeRead::Found(mime, bytes);
                    }
                    CmdOutput::TooLarge(_) => return MimeRead::TooLarge,
                    _ => {}
                }
            }
        }
        // Wayland clipboard query succeeded; skip redundant X11 probes.
        return MimeRead::NotFound;
    }

    if let CmdOutput::Ok(targets_bytes) = run_command_bounded(
        "xclip",
        &["-selection", "clipboard", "-t", "TARGETS", "-o"],
        64 * 1024,
    ) {
        let tstr = String::from_utf8_lossy(&targets_bytes);
        for &mime in mime_types {
            if tstr.lines().any(|l| l.trim() == mime) {
                match run_command_bounded(
                    "xclip",
                    &["-selection", "clipboard", "-t", mime, "-o"],
                    max_bytes,
                ) {
                    CmdOutput::Ok(bytes) if !bytes.is_empty() => {
                        return MimeRead::Found(mime, bytes);
                    }
                    CmdOutput::TooLarge(_) => return MimeRead::TooLarge,
                    _ => {}
                }
            }
        }
    }

    MimeRead::NotFound
}

/// If the clipboard holds raw `image/heic` or `image/heif` MIME bytes, attach them directly
/// without falling through to PNG/thumbnail transcoding.
pub fn read_clipboard_heic_mime(id: usize) -> Option<Result<MediaAttachment, String>> {
    match read_clipboard_mime_bytes(&["image/heic", "image/heif"], MAX_MEDIA_BYTES) {
        MimeRead::TooLarge => Some(Err("Attachment exceeds 20 MB limit".to_string())),
        MimeRead::Found(mime, bytes) => {
            let name = if mime == "image/heif" {
                "clipboard.heif"
            } else {
                "clipboard.heic"
            };
            Some(Ok(MediaAttachment {
                id,
                kind: MediaKind::Image,
                name: name.to_string(),
                mime_type: mime.to_string(),
                uri: String::new(),
                bytes,
            }))
        }
        MimeRead::NotFound => None,
    }
}

/// If the clipboard text points to an existing `.heic` or `.heif` file, load it before attempting
/// generic image decoding so platforms that also place a generic file-icon PNG on the clipboard
/// still attach the real HEIC/HEIF file.
pub fn read_clipboard_heic_path(id: usize) -> Option<Result<MediaAttachment, String>> {
    let txt = read_clipboard_text()?;
    let trimmed = txt.trim().trim_matches(['"', '\'']);
    let p = if trimmed.starts_with("file://") {
        crate::app::tools::path_of_uri(trimmed)
    } else {
        std::path::PathBuf::from(trimmed)
    };
    if p.is_file()
        && matches!(
            classify_media_extension(&p),
            Some((MediaKind::Image, "image/heic" | "image/heif"))
        )
    {
        Some(load_media_attachment(id, &p))
    } else {
        None
    }
}

pub fn read_clipboard_media(id: usize) -> Option<Result<MediaAttachment, String>> {
    if let Some(res) = read_clipboard_heic_mime(id) {
        return Some(res);
    }
    let txt = read_clipboard_text()?;
    let trimmed = txt.trim().trim_matches(['"', '\'']);
    let p = if trimmed.starts_with("file://") {
        crate::app::tools::path_of_uri(trimmed)
    } else {
        std::path::PathBuf::from(trimmed)
    };
    if p.is_file() && classify_media_extension(&p).is_some() {
        Some(load_media_attachment(id, &p))
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct ImageAttachment {
    pub id: usize,
    pub mime_type: String,
    pub data_base64: String,
    pub raw_bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
    /// Pre-rendered compact thumbnail RGB rows (even row count: 2 pixel rows per terminal row)
    pub thumb_rgb: Vec<Vec<(u8, u8, u8)>>,
    /// Crisp downscaled PNG base64 for fast Kitty Graphics Protocol display
    pub thumb_png_base64: String,
}

/// Testable Kitty Graphics Protocol detection honoring `AGY_CLI_GRAPHICS` and explicit
/// `TERM_PROGRAM` (so nested terminals launched from Kitty/Ghostty do not inherit Kitty graphics).
pub fn supports_kitty_graphics_with(
    override_env: Option<&str>,
    term_program: Option<&str>,
    kitty_window_id: bool,
    term: Option<&str>,
) -> bool {
    if let Some(raw) = override_env.map(str::trim).filter(|s| !s.is_empty()) {
        match raw.to_ascii_lowercase().as_str() {
            "kitty" | "1" | "on" | "true" | "yes" => return true,
            "off" | "none" | "false" | "0" | "no" | "iterm2" | "sixel" => return false,
            _ => {}
        }
    }
    if let Some(tp) = term_program.map(str::trim).filter(|s| !s.is_empty()) {
        let lower = tp.to_ascii_lowercase();
        return matches!(lower.as_str(), "kitty" | "wezterm" | "ghostty");
    }
    kitty_window_id
        || term.is_some_and(|t| {
            let lower = t.to_ascii_lowercase();
            lower.contains("kitty") || lower.contains("ghostty")
        })
}

/// Detect whether the active terminal supports the Kitty Graphics Protocol.
pub fn supports_kitty_graphics() -> bool {
    supports_kitty_graphics_with(
        std::env::var("AGY_CLI_GRAPHICS").ok().as_deref(),
        std::env::var("TERM_PROGRAM").ok().as_deref(),
        std::env::var_os("KITTY_WINDOW_ID").is_some_and(|v| !v.is_empty()),
        std::env::var("TERM").ok().as_deref(),
    )
}

/// Resize an image preserving aspect ratio (no upscaling) and encode as base64 PNG for Kitty.
pub fn encode_resized_png_base64(raw_bytes: &[u8], max_w: u32, max_h: u32) -> Option<String> {
    let dyn_img = image::load_from_memory(raw_bytes).ok()?;
    let (ow, oh) = (dyn_img.width().max(1), dyn_img.height().max(1));
    let out_img = if ow > max_w || oh > max_h {
        dyn_img.resize(max_w, max_h, FilterType::Triangle)
    } else {
        dyn_img
    };
    let mut buf = Vec::new();
    out_img
        .write_to(&mut Cursor::new(&mut buf), ImageFormat::Png)
        .ok()?;
    Some(STANDARD.encode(&buf))
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        '+' => [
            0b00000, 0b00100, 0b00100, 0b11111, 0b00100, 0b00100, 0b00000,
        ],
        '0' => [
            0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110,
        ],
        '1' => [
            0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110,
        ],
        '2' => [
            0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111,
        ],
        '3' => [
            0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110,
        ],
        '4' => [
            0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010,
        ],
        '5' => [
            0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110,
        ],
        '6' => [
            0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110,
        ],
        '7' => [
            0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000,
        ],
        '8' => [
            0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110,
        ],
        '9' => [
            0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110,
        ],
        _ => [0; 7],
    }
}

fn blend_rgba(dst: &mut image::Rgba<u8>, src: [u8; 4]) {
    let a = src[3] as f32 / 255.0;
    let inv = 1.0 - a;
    dst[0] = (src[0] as f32 * a + dst[0] as f32 * inv).round() as u8;
    dst[1] = (src[1] as f32 * a + dst[1] as f32 * inv).round() as u8;
    dst[2] = (src[2] as f32 * a + dst[2] as f32 * inv).round() as u8;
    dst[3] = 255;
}

/// Render a dimmed thumbnail PNG with a crisp centered `+N` pill badge for Kitty Graphics mode.
pub fn encode_overflow_thumb_png_base64(thumb_png_b64: &str, overflow: usize) -> Option<String> {
    if overflow == 0 {
        return Some(thumb_png_b64.to_string());
    }
    let raw = STANDARD.decode(thumb_png_b64).ok()?;
    let dyn_img = image::load_from_memory(&raw).ok()?;
    let (ow, oh) = (dyn_img.width().max(1), dyn_img.height().max(1));
    let scale = (OVERFLOW_TILE_PX_W as f32 / ow as f32).min(OVERFLOW_TILE_PX_H as f32 / oh as f32);
    let tw = ((ow as f32 * scale).round() as u32).clamp(1, OVERFLOW_TILE_PX_W);
    let th = ((oh as f32 * scale).round() as u32).clamp(1, OVERFLOW_TILE_PX_H);

    let rgba = dyn_img.to_rgba8();
    let resized = image::imageops::resize(&rgba, tw, th, FilterType::Triangle);

    let scrim = [20u8, 24u8, 34u8, 255u8];
    let mut canvas =
        image::RgbaImage::from_pixel(OVERFLOW_TILE_PX_W, OVERFLOW_TILE_PX_H, image::Rgba(scrim));
    let off_x = (OVERFLOW_TILE_PX_W - tw) / 2;
    let off_y = (OVERFLOW_TILE_PX_H - th) / 2;
    for y in 0..th {
        for x in 0..tw {
            let p = resized.get_pixel(x, y);
            let a = (p[3] as f32 / 255.0) * 0.42;
            let inv = 1.0 - a;
            let r = (p[0] as f32 * a + scrim[0] as f32 * inv).round() as u8;
            let g = (p[1] as f32 * a + scrim[1] as f32 * inv).round() as u8;
            let b = (p[2] as f32 * a + scrim[2] as f32 * inv).round() as u8;
            canvas.put_pixel(off_x + x, off_y + y, image::Rgba([r, g, b, 255]));
        }
    }

    let label = format!("+{overflow}");
    let chars: Vec<char> = label.chars().collect();
    let glyph_units = (chars.len() as u32 * 6).saturating_sub(1);
    let px_scale = ((OVERFLOW_TILE_PX_W - 64) / glyph_units.max(1))
        .min((OVERFLOW_TILE_PX_H - 48) / 7)
        .clamp(2, 7);
    let text_w = glyph_units * px_scale;
    let text_h = 7 * px_scale;
    let pad_x = (px_scale * 3).min((OVERFLOW_TILE_PX_W.saturating_sub(text_w)) / 2);
    let pad_y = (px_scale * 2).min((OVERFLOW_TILE_PX_H.saturating_sub(text_h)) / 2);
    let pill_w = (text_w + pad_x * 2).min(OVERFLOW_TILE_PX_W);
    let pill_h = (text_h + pad_y * 2).min(OVERFLOW_TILE_PX_H);
    let pill_x0 = (OVERFLOW_TILE_PX_W - pill_w) / 2;
    let pill_y0 = (OVERFLOW_TILE_PX_H - pill_h) / 2;
    let pill_x1 = pill_x0 + pill_w;
    let pill_y1 = pill_y0 + pill_h;

    let pill_fill = [12u8, 16u8, 26u8, 215u8];
    let pill_border = [220u8, 230u8, 245u8, 220u8];
    for y in pill_y0..pill_y1 {
        let dy_edge = (y - pill_y0).min(pill_y1 - 1 - y);
        for x in pill_x0..pill_x1 {
            let dx_edge = (x - pill_x0).min(pill_x1 - 1 - x);
            if (dx_edge == 0 && dy_edge <= 1) || (dy_edge == 0 && dx_edge <= 1) {
                continue;
            }
            let src = if dx_edge == 0 || dy_edge == 0 || (dx_edge == 1 && dy_edge == 1) {
                pill_border
            } else {
                pill_fill
            };
            blend_rgba(canvas.get_pixel_mut(x, y), src);
        }
    }

    let text_x0 = pill_x0 + (pill_w.saturating_sub(text_w)) / 2;
    let text_y0 = pill_y0 + (pill_h.saturating_sub(text_h)) / 2;
    for (ci, ch) in chars.into_iter().enumerate() {
        let rows = glyph_5x7(ch);
        let gx0 = text_x0 + (ci as u32 * 6) * px_scale;
        for (ry, row_bits) in rows.into_iter().enumerate() {
            for rx in 0..5u32 {
                if (row_bits >> (4 - rx)) & 1 == 1 {
                    for sy in 0..px_scale {
                        for sx in 0..px_scale {
                            let px = gx0 + rx * px_scale + sx;
                            let py = text_y0 + ry as u32 * px_scale + sy;
                            if px < OVERFLOW_TILE_PX_W && py < OVERFLOW_TILE_PX_H {
                                canvas.put_pixel(px, py, image::Rgba([255, 255, 255, 255]));
                            }
                        }
                    }
                }
            }
        }
    }

    let mut out = Vec::new();
    canvas
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .ok()?;
    Some(STANDARD.encode(&out))
}

pub fn cached_overflow_thumb_png(
    cache: &mut HashMap<(usize, usize), String>,
    img_id: usize,
    thumb_png_b64: &str,
    overflow: usize,
) -> String {
    if overflow == 0 {
        return thumb_png_b64.to_string();
    }
    if let Some(cached) = cache.get(&(img_id, overflow)) {
        return cached.clone();
    }
    let encoded = encode_overflow_thumb_png_base64(thumb_png_b64, overflow)
        .unwrap_or_else(|| thumb_png_b64.to_string());
    if cache.len() > 64 {
        cache.clear();
    }
    cache.insert((img_id, overflow), encoded.clone());
    encoded
}

/// Compute aspect-ratio-preserving cell bounds centered within `area` (assuming cell W:H ≈ 1:2).
pub fn fit_kitty_cells(img_w: u32, img_h: u32, area: Rect) -> Rect {
    if area.width == 0 || area.height == 0 {
        return area;
    }
    let iw = img_w.max(1) as f32;
    let ih = img_h.max(1) as f32;
    let max_cols = area.width as f32;
    let max_rows = area.height as f32;
    // In standard monospace fonts, 1 col ≈ 0.5 * 1 row height -> visual ratio = cols / (rows * 2)
    let target_ratio = iw / ih;
    let (cols, rows) = if target_ratio * (max_rows * 2.0) <= max_cols {
        let r = max_rows;
        let c = (target_ratio * r * 2.0).round().clamp(1.0, max_cols);
        (c as u16, r as u16)
    } else {
        let c = max_cols;
        let r = (c / (target_ratio * 2.0)).round().clamp(1.0, max_rows);
        (c as u16, r as u16)
    };
    Rect {
        x: area.x + area.width.saturating_sub(cols) / 2,
        y: area.y + area.height.saturating_sub(rows) / 2,
        width: cols.max(1),
        height: rows.max(1),
    }
}

/// Delete all active Kitty graphics placements quietly (`q=2` prevents stdin responses).
pub fn write_kitty_clear<W: Write>(w: &mut W) -> io::Result<()> {
    w.write_all(b"\x1b_Ga=d,d=A,q=2\x1b\\")
}

/// Transmit and display a PNG image via the Kitty Graphics Protocol at `rect`.
/// Uses `C=1` (do not move cursor) and `q=2` (suppress responses), wrapped in cursor save/restore.
pub fn write_kitty_image<W: Write>(
    w: &mut W,
    id: u32,
    rect: Rect,
    png_b64: &str,
) -> io::Result<()> {
    if png_b64.is_empty() || rect.width == 0 || rect.height == 0 {
        return Ok(());
    }
    let row = rect.y.saturating_add(1);
    let col = rect.x.saturating_add(1);
    write!(w, "\x1b[s\x1b[{row};{col}H")?;

    let bytes = png_b64.as_bytes();
    let chunks: Vec<&[u8]> = bytes.chunks(4096).collect();
    let total = chunks.len();
    for (idx, chunk) in chunks.into_iter().enumerate() {
        let more = if idx + 1 < total { 1 } else { 0 };
        if idx == 0 {
            write!(
                w,
                "\x1b_Ga=T,f=100,i={id},p=1,c={},r={},C=1,q=2,m={more};",
                rect.width, rect.height
            )?;
        } else {
            write!(w, "\x1b_Gm={more},q=2;")?;
        }
        w.write_all(chunk)?;
        w.write_all(b"\x1b\\")?;
    }
    w.write_all(b"\x1b[u")
}

/// Render an encoded image into an even-height grid of RGB pixels for `▀` half-block display.
pub fn render_image_halfblocks(
    raw_bytes: &[u8],
    max_cols: u16,
    max_rows: u16,
) -> Option<Vec<Vec<(u8, u8, u8)>>> {
    if max_cols < 2 || max_rows < 1 {
        return None;
    }
    let dyn_img = image::load_from_memory(raw_bytes).ok()?;
    let (ow, oh) = (dyn_img.width().max(1), dyn_img.height().max(1));
    let max_pw = max_cols as u32;
    let max_ph = (max_rows as u32 * 2).max(2);

    let scale = (max_pw as f32 / ow as f32).min(max_ph as f32 / oh as f32);
    let tw = ((ow as f32 * scale).round() as u32).clamp(2, max_pw);
    let mut th = ((oh as f32 * scale).round() as u32).clamp(2, max_ph);
    if !th.is_multiple_of(2) {
        if th < max_ph {
            th += 1;
        } else if th > 2 {
            th -= 1;
        }
    }

    let rgba = dyn_img.to_rgba8();
    let resized = image::imageops::resize(&rgba, tw, th, FilterType::Triangle);

    let mut rows = Vec::with_capacity(th as usize);
    for y in 0..th {
        let mut row = Vec::with_capacity(tw as usize);
        for x in 0..tw {
            let p = resized.get_pixel(x, y);
            let a = p[3] as f32 / 255.0;
            let bg = (26.0f32, 32.0f32, 46.0f32);
            let r = (p[0] as f32 * a + bg.0 * (1.0 - a)).round() as u8;
            let g = (p[1] as f32 * a + bg.1 * (1.0 - a)).round() as u8;
            let b = (p[2] as f32 * a + bg.2 * (1.0 - a)).round() as u8;
            row.push((r, g, b));
        }
        rows.push(row);
    }
    Some(rows)
}

pub fn decode_image_attachment(
    id: usize,
    bytes: Vec<u8>,
    mime_hint: Option<&str>,
) -> Result<ImageAttachment, String> {
    if bytes.is_empty() {
        return Err("Clipboard image data is empty".to_string());
    }
    let dyn_img =
        image::load_from_memory(&bytes).map_err(|e| format!("Failed to decode image: {e}"))?;
    let width = dyn_img.width();
    let height = dyn_img.height();
    let guessed = image::guess_format(&bytes).ok().map(format_to_mime);
    let raw_mime = mime_hint
        .map(str::to_string)
        .or(guessed.map(str::to_string))
        .unwrap_or_else(|| "image/png".to_string());

    let thumb_rgb = render_image_halfblocks(&bytes, 16, 4).unwrap_or_default();
    let (mime_type, data_base64) = prepare_prompt_image(&dyn_img, &bytes, raw_mime);
    let thumb_png_base64 =
        encode_resized_png_base64(&bytes, 480, 270).unwrap_or_else(|| data_base64.clone());
    let byte_len = bytes.len();

    Ok(ImageAttachment {
        id,
        mime_type,
        data_base64,
        raw_bytes: bytes,
        width,
        height,
        byte_len,
        thumb_rgb,
        thumb_png_base64,
    })
}

/// Downscale oversized (>1920px) pasted images for prompt upload while keeping small images untouched.
fn prepare_prompt_image(
    dyn_img: &image::DynamicImage,
    bytes: &[u8],
    raw_mime: String,
) -> (String, String) {
    const MAX_DIM: u32 = 1920;
    if dyn_img.width() > MAX_DIM || dyn_img.height() > MAX_DIM {
        let resized = dyn_img.resize(MAX_DIM, MAX_DIM, FilterType::Triangle);
        let mut png = std::io::Cursor::new(Vec::new());
        if resized.write_to(&mut png, ImageFormat::Png).is_ok() {
            let out = png.into_inner();
            if out.len() < bytes.len() {
                return ("image/png".to_string(), STANDARD.encode(&out));
            }
        }
    }
    (raw_mime, STANDARD.encode(bytes))
}

fn format_to_mime(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Png => "image/png",
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::WebP => "image/webp",
        ImageFormat::Gif => "image/gif",
        ImageFormat::Bmp => "image/bmp",
        _ => "image/png",
    }
}

/// Read an image from the system clipboard (`wl-paste`, `xclip`, or local image file URI/path).
pub fn read_clipboard_image(next_id: usize) -> Result<ImageAttachment, String> {
    const IMAGE_MIMES: [&str; 5] = [
        "image/png",
        "image/jpeg",
        "image/webp",
        "image/gif",
        "image/bmp",
    ];

    #[cfg(any(windows, target_os = "macos"))]
    if let Ok(img) = arboard::Clipboard::new().and_then(|mut c| c.get_image())
        && let Some(rgba) =
            image::RgbaImage::from_raw(img.width as u32, img.height as u32, img.bytes.into_owned())
    {
        let mut png = std::io::Cursor::new(Vec::new());
        if rgba.write_to(&mut png, ImageFormat::Png).is_ok() {
            return decode_image_attachment(next_id, png.into_inner(), Some("image/png"));
        }
    }

    // 1. Wayland & 2. X11 bounded read with timeout
    match read_clipboard_mime_bytes(&IMAGE_MIMES, MAX_MEDIA_BYTES) {
        MimeRead::Found(mime, bytes) => {
            return decode_image_attachment(next_id, bytes, Some(mime));
        }
        MimeRead::TooLarge => {
            return Err("Image exceeds 20 MB limit".to_string());
        }
        MimeRead::NotFound => {}
    }

    // 3. Fallback: clipboard holds a file path or file:// URI pointing to an image file
    if let Some(txt) = read_clipboard_text() {
        let trimmed = txt.trim().trim_matches(['"', '\'']);
        let p = if trimmed.starts_with("file://") {
            crate::app::tools::path_of_uri(trimmed)
        } else {
            Path::new(trimmed).to_path_buf()
        };
        if p.is_file()
            && let Some(ext) = p.extension().and_then(|e| e.to_str())
        {
            let ext_l = ext.to_ascii_lowercase();
            let mime = match ext_l.as_str() {
                "png" => Some("image/png"),
                "jpg" | "jpeg" => Some("image/jpeg"),
                "webp" => Some("image/webp"),
                "gif" => Some("image/gif"),
                "bmp" => Some("image/bmp"),
                _ => None,
            };
            if let Some(m) = mime
                && let Ok(bytes) = std::fs::read(&p)
            {
                return decode_image_attachment(next_id, bytes, Some(m));
            }
        }
    }

    Err("No image in clipboard (use Ctrl+Shift+V to paste text)".to_string())
}

/// Read plain text from the system clipboard (`wl-paste`, `xclip`, `xsel`).
pub fn read_clipboard_text() -> Option<String> {
    #[cfg(any(windows, target_os = "macos"))]
    if let Ok(text) = arboard::Clipboard::new().and_then(|mut c| c.get_text())
        && !text.is_empty()
    {
        return Some(text);
    }
    const MAX_TEXT_BYTES: usize = 16 * 1024 * 1024;
    if let CmdOutput::Ok(types_bytes) =
        run_command_bounded("wl-paste", &["--list-types"], 64 * 1024)
    {
        let types_str = String::from_utf8_lossy(&types_bytes);
        for mime in ["text/plain;charset=utf-8", "text/plain"] {
            if types_str.lines().any(|l| l.trim() == mime) {
                match run_command_bounded(
                    "wl-paste",
                    &["--no-newline", "--type", mime],
                    MAX_TEXT_BYTES,
                ) {
                    CmdOutput::Ok(out) | CmdOutput::TooLarge(out) => {
                        let text = String::from_utf8_lossy(&out).to_string();
                        if !text.is_empty() {
                            return Some(text);
                        }
                    }
                    CmdOutput::Failed => {}
                }
            }
        }
        return None;
    }
    for (cmd, args) in [
        ("xclip", &["-selection", "clipboard", "-o"][..]),
        ("xsel", &["--clipboard", "--output"][..]),
    ] {
        match run_command_bounded(cmd, args, MAX_TEXT_BYTES) {
            CmdOutput::Ok(out) | CmdOutput::TooLarge(out) => {
                let text = String::from_utf8_lossy(&out).to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
            CmdOutput::Failed => {}
        }
    }
    None
}

/// Copy text to system clipboard using OSC 52 (works over SSH & in Kitty/modern terminals)
/// plus async fallback to `wl-copy` / `xclip` / `xsel`.
pub fn copy_to_clipboard(text: &str) {
    // Tests must not touch the clipboard
    if !io::stdout().is_terminal() {
        return;
    }
    let encoded = STANDARD.encode(text.as_bytes());
    let osc52 = format!("\x1b]52;c;{encoded}\x07");
    let mut stdout = io::stdout();
    let _ = stdout.write_all(osc52.as_bytes());
    let _ = stdout.flush();

    let owned = text.to_string();
    #[cfg(any(windows, target_os = "macos"))]
    if arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(owned.clone()))
        .is_ok()
    {
        return;
    }
    std::thread::spawn(move || {
        for (cmd, args) in [
            ("wl-copy", &[][..]),
            ("xclip", &["-selection", "clipboard"][..]),
            ("xsel", &["--clipboard", "--input"][..]),
        ] {
            if let Ok(mut child) = Command::new(cmd)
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn decodes_in_memory_png_and_builds_even_halfblock_thumbnail() {
        let img = image::RgbImage::from_fn(4, 4, |x, y| {
            image::Rgb([(x * 60) as u8, (y * 60) as u8, 200])
        });
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();

        let att = decode_image_attachment(1, png_bytes, None).unwrap();
        assert_eq!(att.id, 1);
        assert_eq!(att.mime_type, "image/png");
        assert_eq!(att.width, 4);
        assert_eq!(att.height, 4);
        assert!(!att.data_base64.is_empty());
        assert!(!att.thumb_png_base64.is_empty());
        assert!(!att.thumb_rgb.is_empty());
        assert_eq!(att.thumb_rgb.len() % 2, 0);
    }

    #[test]
    fn kitty_fit_and_escape_sequence_preserve_aspect_and_quiet_flags() {
        let box_rect = Rect::new(2, 20, 16, 4);
        let fitted = fit_kitty_cells(1440, 900, box_rect);
        assert_eq!(fitted.height, 4);
        assert!(fitted.width >= 12 && fitted.width <= 14);
        assert!(fitted.x >= box_rect.x);

        let portrait = fit_kitty_cells(900, 1440, box_rect);
        assert_eq!(portrait.height, 4);
        assert!(portrait.width <= 6);

        let mut out = Vec::new();
        let payload = "A".repeat(5000);
        write_kitty_image(&mut out, 7, fitted, &payload).unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.starts_with("\x1b[s\x1b["));
        assert!(s.contains("a=T,f=100,i=7,p=1"));
        assert!(s.contains("C=1,q=2,m=1;"));
        assert!(s.contains("\x1b_Gm=0,q=2;"));
        assert!(s.ends_with("\x1b[u"));
    }

    #[test]
    fn overflow_thumb_badge_produces_scaled_png_overlay() {
        let img = image::RgbImage::from_fn(8, 8, |x, y| {
            image::Rgb([(x * 30) as u8, (y * 30) as u8, 210])
        });
        let mut png_bytes = Vec::new();
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut Cursor::new(&mut png_bytes), ImageFormat::Png)
            .unwrap();
        let att = decode_image_attachment(1, png_bytes, None).unwrap();

        for overflow in [2usize, 12usize] {
            let badge_b64 = encode_overflow_thumb_png_base64(&att.thumb_png_base64, overflow)
                .expect("overlay PNG encoding should succeed");
            assert_ne!(badge_b64, att.thumb_png_base64);
            let decoded_bytes = STANDARD.decode(&badge_b64).unwrap();
            let badge_img = image::load_from_memory(&decoded_bytes).unwrap();
            assert_eq!(
                (badge_img.width(), badge_img.height()),
                (OVERFLOW_TILE_PX_W, OVERFLOW_TILE_PX_H)
            );
        }
    }

    #[test]
    fn downscales_oversized_images_for_upload_while_keeping_dimensions() {
        let big = image::RgbImage::from_fn(2400, 1200, |x, y| {
            image::Rgb([(x % 255) as u8, (y % 255) as u8, ((x ^ y) % 255) as u8])
        });
        let mut big_png = Vec::new();
        image::DynamicImage::ImageRgb8(big)
            .write_to(&mut Cursor::new(&mut big_png), ImageFormat::Png)
            .unwrap();
        let orig_len = big_png.len();
        let att = decode_image_attachment(1, big_png, None).unwrap();
        assert_eq!((att.width, att.height), (2400, 1200));
        assert_eq!(att.byte_len, orig_len);
        let uploaded = STANDARD.decode(&att.data_base64).unwrap();
        let up_img = image::load_from_memory(&uploaded).unwrap();
        assert!(up_img.width() <= 1920 && up_img.height() <= 1920);
        assert!(uploaded.len() < orig_len);
    }

    #[test]
    fn classifies_and_loads_media_attachments_with_size_limit() {
        assert_eq!(
            classify_media_extension(Path::new("/tmp/doc.PDF")),
            Some((MediaKind::Pdf, "application/pdf"))
        );
        assert_eq!(
            classify_media_extension(Path::new("/tmp/voice.mp3")),
            Some((MediaKind::Audio, "audio/mpeg"))
        );
        assert_eq!(
            classify_media_extension(Path::new("/tmp/clip.MP4")),
            Some((MediaKind::Video, "video/mp4"))
        );
        assert_eq!(classify_media_extension(Path::new("/tmp/notes.txt")), None);

        let dir = std::env::temp_dir().join(format!(
            "xagy_media_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let pdf_path = dir.join("spec.pdf");
        std::fs::write(&pdf_path, b"%PDF-1.4\nhello\n").unwrap();
        let att = load_media_attachment(1, &pdf_path).unwrap();
        assert_eq!(att.kind, MediaKind::Pdf);
        assert_eq!(att.kind.badge(), "PDF");
        assert_eq!(att.mime_type, "application/pdf");
        assert_eq!(att.name, "spec.pdf");
        assert!(att.uri.starts_with("file:///"));
        assert!(att.uri.ends_with("spec.pdf"));

        let txt_path = dir.join("plain.txt");
        std::fs::write(&txt_path, b"not media").unwrap();
        assert!(load_media_attachment(2, &txt_path).is_err());

        let big_path = dir.join("huge.wav");
        let f = std::fs::File::create(&big_path).unwrap();
        f.set_len(MAX_MEDIA_BYTES as u64 + 1).unwrap();
        assert!(
            load_media_attachment(3, &big_path)
                .unwrap_err()
                .contains("20 MB")
        );

        assert_eq!(
            classify_media_extension(Path::new("/tmp/photo.HEIC")),
            Some((MediaKind::Image, "image/heic"))
        );
        assert_eq!(
            classify_media_extension(Path::new("/tmp/burst.heif")),
            Some((MediaKind::Image, "image/heif"))
        );
        let heic_path = dir.join("photo.heic");
        std::fs::write(&heic_path, b"ftypheic-fake-bytes").unwrap();
        let heic = load_media_attachment(4, &heic_path).unwrap();
        assert_eq!(heic.kind, MediaKind::Image);
        assert_eq!(heic.badge(), "HEIC");
        assert_eq!(heic.mime_type, "image/heic");

        let heif_path = dir.join("burst.heif");
        std::fs::write(&heif_path, b"ftypmif1-fake-bytes").unwrap();
        let heif = load_media_attachment(5, &heif_path).unwrap();
        assert_eq!(heif.kind, MediaKind::Image);
        assert_eq!(heif.badge(), "HEIF");
        assert_eq!(heif.mime_type, "image/heif");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn detects_kitty_graphics_with_override_and_nested_terminal_priority() {
        // Explicit AGY_CLI_GRAPHICS overrides everything.
        assert!(supports_kitty_graphics_with(
            Some("kitty"),
            Some("vscode"),
            false,
            Some("xterm-256color")
        ));
        assert!(!supports_kitty_graphics_with(
            Some("off"),
            Some("ghostty"),
            true,
            Some("xterm-kitty")
        ));
        assert!(!supports_kitty_graphics_with(
            Some("iterm2"),
            None,
            true,
            Some("xterm-kitty")
        ));
        assert!(!supports_kitty_graphics_with(
            Some("sixel"),
            Some("kitty"),
            true,
            Some("xterm-kitty")
        ));
        assert!(!supports_kitty_graphics_with(
            Some("no"),
            Some("kitty"),
            true,
            Some("xterm-kitty")
        ));
        // Explicit non-Kitty TERM_PROGRAM blocks inherited KITTY_WINDOW_ID / TERM.
        assert!(!supports_kitty_graphics_with(
            None,
            Some("vscode"),
            true,
            Some("xterm-kitty")
        ));
        assert!(!supports_kitty_graphics_with(
            None,
            Some("iTerm.app"),
            true,
            Some("xterm-kitty")
        ));
        assert!(!supports_kitty_graphics_with(
            None,
            Some("Apple_Terminal"),
            true,
            Some("xterm-ghostty")
        ));
        // Explicit Kitty / WezTerm / Ghostty TERM_PROGRAM enables Kitty graphics.
        assert!(supports_kitty_graphics_with(
            None,
            Some("kitty"),
            false,
            Some("xterm-256color")
        ));
        assert!(supports_kitty_graphics_with(
            None,
            Some("WezTerm"),
            false,
            Some("xterm-256color")
        ));
        assert!(supports_kitty_graphics_with(
            None,
            Some("ghostty"),
            false,
            None
        ));
        // Without TERM_PROGRAM, fall back to KITTY_WINDOW_ID / case-insensitive TERM.
        assert!(supports_kitty_graphics_with(None, None, true, None));
        assert!(supports_kitty_graphics_with(
            None,
            None,
            false,
            Some("XTERM-KITTY")
        ));
        assert!(!supports_kitty_graphics_with(
            None,
            None,
            false,
            Some("xterm-256color")
        ));
    }
}
