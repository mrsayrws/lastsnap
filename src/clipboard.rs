//! Clipboard history. A tiny background thread polls the Windows clipboard
//! every ~300 ms (no hooks, no polling of keyboard state), keeps pinned and
//! recent entries in memory and never writes them to disk.

use arboard::{Clipboard, ImageData};
use chrono::{DateTime, Local};
use crossbeam_channel::{unbounded, Receiver, Sender};
use std::borrow::Cow;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[derive(Clone)]
pub enum ClipContent {
    Text(String),
    Image {
        png: Arc<Vec<u8>>,
        width: u32,
        height: u32,
        /// Small RGBA preview for the list (max 96x64).
        thumb: Arc<Vec<u8>>,
        thumb_w: u32,
        thumb_h: u32,
    },
}

#[derive(Clone)]
pub struct ClipItem {
    pub id: u64,
    pub hash: u64,
    pub content: ClipContent,
    pub created: DateTime<Local>,
    pub pinned: bool,
}

impl ClipItem {
    pub fn preview(&self) -> String {
        match &self.content {
            ClipContent::Text(t) => {
                let cleaned: String = t
                    .chars()
                    .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
                    .collect();
                let trimmed = cleaned.trim();
                if trimmed.chars().count() > 220 {
                    let mut s: String = trimmed.chars().take(220).collect();
                    s.push('…');
                    s
                } else {
                    trimmed.to_string()
                }
            }
            ClipContent::Image {
                width, height, ..
            } => format!("Image  ·  {} × {}", width, height),
        }
    }

    pub fn char_count(&self) -> usize {
        match &self.content {
            ClipContent::Text(t) => t.chars().count(),
            ClipContent::Image {
                width, height, ..
            } => (*width as usize) * (*height as usize),
        }
    }

    pub fn time_label(&self) -> String {
        let now = Local::now();
        let delta = now.signed_duration_since(self.created);
        let secs = delta.num_seconds().max(0);
        if secs < 60 {
            "just now".to_string()
        } else if secs < 3600 {
            format!("{}m ago", secs / 60)
        } else if secs < 86_400 {
            format!("{}h ago", secs / 3600)
        } else {
            self.created.format("%b %d").to_string()
        }
    }
}

pub struct ClipboardStore {
    pub items: Vec<ClipItem>,
    pub last_hash: u64,
    pub text_limit: usize,
    pub image_limit: usize,
    next_id: u64,
    version: u64,
}

impl ClipboardStore {
    pub fn new(text_limit: usize, image_limit: usize) -> Self {
        Self {
            items: Vec::new(),
            last_hash: 0,
            text_limit: text_limit.max(10),
            image_limit: image_limit.max(2),
            next_id: 1,
            version: 1,
        }
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    pub fn touch(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    pub fn set_limits(&mut self, text_limit: usize, image_limit: usize) {
        self.text_limit = text_limit.max(10);
        self.image_limit = image_limit.max(2);
        self.enforce_limits();
        self.touch();
    }

    pub fn clear(&mut self) {
        self.items.retain(|i| i.pinned);
        self.last_hash = 0;
        self.touch();
    }

    pub fn push_text(&mut self, text: String) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        let hash = hash_parts(1, &[text.as_bytes()]);
        self.insert(ClipContent::Text(text), hash);
        true
    }

    pub fn push_image_png(
        &mut self,
        png: Vec<u8>,
        width: u32,
        height: u32,
    ) -> bool {
        let Some(thumb) = make_thumbnail(&png, 112, 76) else {
            let hash = hash_parts(2, &[&width.to_le_bytes(), &height.to_le_bytes(), &png]);
            self.insert(
                ClipContent::Image {
                    png: Arc::new(png),
                    width,
                    height,
                    thumb: Arc::new(Vec::new()),
                    thumb_w: 0,
                    thumb_h: 0,
                },
                hash,
            );
            return true;
        };
        let (thumb_w, thumb_h, thumb_rgba) = thumb;
        let hash = hash_parts(2, &[&width.to_le_bytes(), &height.to_le_bytes(), &png]);
        self.insert(
            ClipContent::Image {
                png: Arc::new(png),
                width,
                height,
                thumb: Arc::new(thumb_rgba),
                thumb_w,
                thumb_h,
            },
            hash,
        );
        true
    }

    pub fn push_image_rgba(&mut self, rgba: &[u8], width: u32, height: u32) -> bool {
        let Some(img) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) else {
            return false;
        };
        let mut png = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut png);
        if image::DynamicImage::ImageRgba8(img)
            .write_to(&mut cursor, image::ImageFormat::Png)
            .is_err()
        {
            return false;
        }
        let thumb = make_thumbnail_from_rgba(rgba, width, height, 112, 76);
        let (thumb_w, thumb_h, thumb_rgba) = thumb;
        let hash = hash_image(rgba, width, height);
        self.insert(
            ClipContent::Image {
                png: Arc::new(png),
                width,
                height,
                thumb: Arc::new(thumb_rgba),
                thumb_w,
                thumb_h,
            },
            hash,
        );
        true
    }

    fn insert(&mut self, content: ClipContent, hash: u64) {
        // De-duplicate: identical content gets bumped to the top.
        if let Some(pos) = self.items.iter().position(|i| i.hash == hash) {
            let mut item = self.items.remove(pos);
            item.created = Local::now();
            self.items.insert(0, item);
            self.enforce_limits();
            self.touch();
            return;
        }
        let id = self.next_id;
        self.next_id += 1;
        self.items.insert(
            0,
            ClipItem {
                id,
                hash,
                content,
                created: Local::now(),
                pinned: false,
            },
        );
        self.enforce_limits();
        self.touch();
    }

    fn enforce_limits(&mut self) {
        // Keep pinned items, drop the oldest unpinned items over the limits.
        let mut text_seen = 0usize;
        let mut image_seen = 0usize;
        let mut keep = Vec::with_capacity(self.items.len());
        for item in self.items.drain(..) {
            if item.pinned {
                keep.push(item);
                continue;
            }
            match &item.content {
                ClipContent::Text(_) => {
                    text_seen += 1;
                    if text_seen <= self.text_limit {
                        keep.push(item);
                    }
                }
                ClipContent::Image { .. } => {
                    image_seen += 1;
                    if image_seen <= self.image_limit {
                        keep.push(item);
                    }
                }
            }
        }
        self.items = keep;
        self.sort();
    }

    fn sort(&mut self) {
        self.items.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then_with(|| b.created.cmp(&a.created))
        });
    }

    pub fn toggle_pin(&mut self, id: u64) {
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.pinned = !item.pinned;
            self.sort();
            self.touch();
        }
    }

    pub fn remove(&mut self, id: u64) {
        self.items.retain(|i| i.id != id);
        self.touch();
    }

    pub fn paste_item(&mut self, id: u64) -> bool {
        let Some(item) = self.items.iter().find(|i| i.id == id).cloned() else {
            return false;
        };
        let ok = match item.content {
            ClipContent::Text(text) => with_clipboard_retry(|| {
                let mut cb = Clipboard::new().ok()?;
                cb.set_text(text.clone()).ok()
            }),
            ClipContent::Image { png, width, height, .. } => {
                let Ok(img) = image::load_from_memory(&png) else {
                    return false;
                };
                let rgba = img.to_rgba8();
                let bytes = rgba.into_raw();
                with_clipboard_retry(|| {
                    let mut cb = Clipboard::new().ok()?;
                    cb.set_image(ImageData {
                        width: width as usize,
                        height: height as usize,
                        bytes: Cow::Owned(bytes.clone()),
                    })
                    .ok()
                })
            }
        };
        if ok {
            self.last_hash = item.hash;
        }
        ok
    }

    pub fn copy_text(&mut self, text: &str) -> bool {
        let ok = with_clipboard_retry(|| {
            let mut cb = Clipboard::new().ok()?;
            cb.set_text(text.to_string()).ok()
        });
        if !ok {
            return false;
        }
        self.last_hash = hash_parts(1, &[text.as_bytes()]);
        if !text.trim().is_empty() {
            self.insert(ClipContent::Text(text.to_string()), self.last_hash);
        }
        true
    }

    pub fn copy_image(&mut self, rgba: &[u8], width: u32, height: u32) -> bool {
        // The monitor thread polls the clipboard every ~320 ms, so a write can
        // briefly collide with an open handle. Retry a few times before failing.
        // arboard 3.7's Windows image setter can fail with error 1418 on
        // repeated writes, so we place PNG + CF_DIBV5 on the clipboard with
        // the Win32 API directly.
        let ok = with_clipboard_retry(|| set_image_win32(rgba, width, height).then_some(()));
        crate::debug_log(&format!(
            "clipboard: copy_image {}x{} ok={}",
            width, height, ok
        ));
        if !ok {
            return false;
        }
        self.last_hash = hash_image(rgba, width, height);
        self.push_image_rgba(rgba, width, height);
        true
    }
}

/// Places an RGBA image on the Windows clipboard as both `PNG` (for modern
/// apps and browsers) and `CF_DIBV5` (for Word, Paint, Explorer, …).
fn set_image_win32(rgba: &[u8], width: u32, height: u32) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE};
    use windows::Win32::Graphics::Gdi::{BITMAPV5HEADER, BI_BITFIELDS, LCS_GM_IMAGES};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::System::Ole::CF_DIBV5;

    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return false;
    }

    // ---- CF_DIBV5: header + bottom-up BGRA pixels --------------------------
    let header_size = std::mem::size_of::<BITMAPV5HEADER>();
    let pixel_bytes = w * h * 4;
    let mut dib = vec![0u8; header_size + pixel_bytes];
    let header = BITMAPV5HEADER {
        bV5Size: header_size as u32,
        bV5Width: width as i32,
        bV5Height: height as i32,
        bV5Planes: 1,
        bV5BitCount: 32,
        bV5Compression: BI_BITFIELDS,
        bV5SizeImage: pixel_bytes as u32,
        bV5RedMask: 0x00ff_0000,
        bV5GreenMask: 0x0000_ff00,
        bV5BlueMask: 0x0000_00ff,
        bV5AlphaMask: 0xff00_0000,
        bV5CSType: 0x7352_4742, // LCS_sRGB
        bV5Intent: LCS_GM_IMAGES as u32,
        ..Default::default()
    };
    unsafe {
        std::ptr::copy_nonoverlapping(
            &header as *const BITMAPV5HEADER as *const u8,
            dib.as_mut_ptr(),
            header_size,
        );
    }
    let mut dst = header_size;
    for y in (0..h).rev() {
        let row = &rgba[y * w * 4..(y + 1) * w * 4];
        for px in row.chunks_exact(4) {
            dib[dst] = px[2];
            dib[dst + 1] = px[1];
            dib[dst + 2] = px[0];
            dib[dst + 3] = px[3];
            dst += 4;
        }
    }

    // ---- PNG ---------------------------------------------------------------
    let png = encode_png_rgba(rgba, width, height);

    unsafe fn put_fmt(bytes: &[u8], fmt: u32) -> bool {
        let Ok(mem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) }) else {
            return false;
        };
        let ptr = unsafe { GlobalLock(mem) } as *mut u8;
        if ptr.is_null() {
            let _ = unsafe { GlobalFree(mem) };
            return false;
        }
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, bytes.len()) };
        let _ = unsafe { GlobalUnlock(mem) };
        if unsafe { SetClipboardData(fmt, HANDLE(mem.0)) }.is_err() {
            let _ = unsafe { GlobalFree(mem) };
            return false;
        }
        true
    }

    unsafe {
        if OpenClipboard(None).is_err() {
            return false;
        }
        let mut ok = false;
        if EmptyClipboard().is_ok() {
            ok = put_fmt(&dib, CF_DIBV5.0 as u32);
            if ok {
                if let Some(png) = &png {
                    let fmt = RegisterClipboardFormatW(w!("PNG"));
                    if fmt != 0 {
                        let _ = put_fmt(png, fmt);
                    }
                }
            }
        }
        let _ = CloseClipboard();
        ok
    }
}

fn encode_png_rgba(rgba: &[u8], width: u32, height: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().ok()?;
    writer.write_image_data(rgba).ok()?;
    writer.finish().ok()?;
    Some(out)
}

/// Runs a clipboard write with short retries so transient "clipboard busy"
/// errors from other processes (including our own monitor) don't fail the copy.
fn with_clipboard_retry(mut write: impl FnMut() -> Option<()>) -> bool {
    for attempt in 0..6 {
        if write().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(18 * (attempt + 1)));
    }
    false
}

pub struct ClipboardMonitor {
    stop: Arc<AtomicBool>,
    pub changes: Receiver<()>,
    join: Option<JoinHandle<()>>,
}

impl ClipboardMonitor {
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Drop for ClipboardMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

pub fn start_monitor(
    store: Arc<Mutex<ClipboardStore>>,
) -> ClipboardMonitor {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = stop.clone();
    let (tx, rx) = unbounded::<()>();
    let join = std::thread::Builder::new()
        .name("lastsnap-clipboard".into())
        .spawn(move || monitor_loop(store, stop_thread, tx))
        .ok();
    ClipboardMonitor {
        stop,
        changes: rx,
        join,
    }
}

fn monitor_loop(
    store: Arc<Mutex<ClipboardStore>>,
    stop: Arc<AtomicBool>,
    changed: Sender<()>,
) {
    let mut last_seen_hash = 0u64;
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(320));
        let Ok(mut cb) = Clipboard::new() else {
            continue;
        };

        // Text first. Windows exposes a text representation for some images
        // (file paths, HTML alt text), so only treat it as a copy if it has
        // actual content.
        if let Ok(text) = cb.get_text() {
            if !text.trim().is_empty() {
                let hash = hash_parts(1, &[text.as_bytes()]);
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                if hash != last_seen_hash && hash != guard.last_hash {
                    last_seen_hash = hash;
                    guard.push_text(text);
                    guard.last_hash = hash;
                    let _ = changed.send(());
                } else {
                    last_seen_hash = hash;
                }
                drop(guard);
                continue;
            }
        }

        if let Ok(img) = cb.get_image() {
            let (w, h) = (img.width as u32, img.height as u32);
            let hash = hash_image(&img.bytes, w, h);
            if hash != last_seen_hash {
                let mut guard = store.lock().unwrap_or_else(|e| e.into_inner());
                if hash != guard.last_hash {
                    last_seen_hash = hash;
                    guard.push_image_rgba(&img.bytes, w, h);
                    guard.last_hash = hash;
                    let _ = changed.send(());
                } else {
                    last_seen_hash = hash;
                }
            }
        }
    }
}

pub fn hash_parts(tag: u8, parts: &[&[u8]]) -> u64 {
    let mut h = DefaultHasher::new();
    tag.hash(&mut h);
    for p in parts {
        p.hash(&mut h);
    }
    h.finish()
}

pub fn hash_image(rgba: &[u8], width: u32, height: u32) -> u64 {
    hash_parts(2, &[&width.to_le_bytes(), &height.to_le_bytes(), rgba])
}

fn make_thumbnail(png: &[u8], max_w: u32, max_h: u32) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(png).ok()?.to_rgba8();
    let (w, h) = (img.width(), img.height());
    let (tw, th) = fit(w, h, max_w, max_h);
    let resized = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
    Some((tw, th, resized.into_raw()))
}

fn make_thumbnail_from_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    max_w: u32,
    max_h: u32,
) -> (u32, u32, Vec<u8>) {
    let Some(img) = image::RgbaImage::from_raw(width, height, rgba.to_vec()) else {
        return (0, 0, Vec::new());
    };
    let (tw, th) = fit(width, height, max_w, max_h);
    let resized = image::imageops::resize(&img, tw, th, image::imageops::FilterType::Triangle);
    (tw, th, resized.into_raw())
}

fn fit(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1, 1);
    }
    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    (
        ((w as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
    )
}
