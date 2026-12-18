//! LastSnap application shell: frameless window chrome, the Home / Clipboard /
//! Settings views, the Ctrl+V palette and the capture orchestration.

use crate::clipboard::{
    start_monitor, ClipContent, ClipItem, ClipboardMonitor, ClipboardStore,
};
use crate::config::{Config, ThemeMode};
use crate::document::Document;
use crate::editor::{show_editor, EditorState};
use crate::events::{self, AppEvent};
use crate::hook::CtrlVHook;
use crate::ocr::{self, OcrLanguage};
use crate::platform;
use crate::text::TextRenderer;
use crate::tray;
use crate::theme::{
    self, badge, button, icon_button, mono, paint_icon, paint_logo, regular, segmented,
    semibold, text_button, toggle, ButtonKind, Icon, Palette,
};
use crate::widgets::{
    rgba_texture, section_label, shaped_input, ShapedBlock, ShapedInputOpts, ShapedInputState,
};
use crossbeam_channel::{unbounded, Receiver, Sender, TryRecvError};
use eframe::egui::{
    self, pos2, vec2, Align, Align2, Color32, Context, CornerRadius, CursorIcon, Id, Key,
    Layout, Pos2, Rect, Response, RichText, ScrollArea, Sense, Shape, Stroke, StrokeKind,
    TextureHandle, TextureOptions, Ui, UiBuilder, Vec2, ViewportCommand,
};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState as GHotKeyState};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};

// ---------------------------------------------------------------------------
// Globals: UI wake-ups, event queue, capture channel
// ---------------------------------------------------------------------------

static UI_WAKE: OnceLock<Context> = OnceLock::new();
static EVENT_QUEUE: OnceLock<Mutex<VecDeque<AppEvent>>> = OnceLock::new();
static CAPTURE_TX: OnceLock<Sender<CaptureOutcome>> = OnceLock::new();
static CAPTURE_RX: OnceLock<Receiver<CaptureOutcome>> = OnceLock::new();

pub fn wake() {
    if let Some(ctx) = UI_WAKE.get() {
        ctx.request_repaint();
    }
}

/// Forwarder thread: moves tray/hook/hotkey events into a queue the UI drains
/// on its own thread and wakes the egui loop.
pub fn init_event_forwarder(rx: Receiver<AppEvent>) {
    let _ = EVENT_QUEUE.set(Mutex::new(VecDeque::new()));
    std::thread::Builder::new()
        .name("lastsnap-events".into())
        .spawn(move || {
            while let Ok(ev) = rx.recv() {
                if let Some(queue) = EVENT_QUEUE.get() {
                    if let Ok(mut q) = queue.lock() {
                        q.push_back(ev);
                    }
                }
                wake();
            }
        })
        .ok();
}

pub fn push_event(ev: AppEvent) {
    if let Some(queue) = EVENT_QUEUE.get() {
        if let Ok(mut q) = queue.lock() {
            q.push_back(ev);
        }
    }
    wake();
}

fn drain_events() -> Vec<AppEvent> {
    EVENT_QUEUE
        .get()
        .and_then(|q| q.lock().ok().map(|mut q| q.drain(..).collect()))
        .unwrap_or_default()
}

pub enum CaptureOutcome {
    Captured {
        image: image::RgbaImage,
        width: u32,
        height: u32,
    },
    Cancelled,
    Failed(String),
}

fn capture_sender() -> Option<Sender<CaptureOutcome>> {
    CAPTURE_TX.get().cloned()
}

fn capture_receiver() -> Option<Receiver<CaptureOutcome>> {
    CAPTURE_RX.get().cloned()
}

// ---------------------------------------------------------------------------
// View & state types
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    Home,
    Clipboard,
    Settings,
    Editor,
}

enum LaunchRequest {
    View(View),
    Open(PathBuf),
}

/// Called by a second instance before it wakes the running copy: stores the
/// requested view (or image to open) so shortcuts like "LastSnap Settings"
/// land on the right page instead of just showing Home.
/// Returns `true` when a request was written.
pub fn write_launch_request(args: &[String]) -> bool {
    let mut request: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if let Some(v) = a.strip_prefix("--view=") {
            request = Some(format!("view={}", v));
        } else if a == "--settings" {
            request = Some("view=settings".to_string());
        } else if a == "--clipboard" {
            request = Some("view=clipboard".to_string());
        } else if a == "--open" {
            if let Some(p) = args.get(i + 1) {
                request = Some(format!("open={}", p));
                i += 1;
            }
        } else if !a.starts_with('-') && Path::new(a).is_file() && request.is_none() {
            request = Some(format!("open={}", a));
        }
        i += 1;
    }
    let Some(req) = request else {
        return false;
    };
    let dir = crate::config::Config::dir();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("launch-request.txt"), req);
    true
}

fn take_launch_request() -> Option<LaunchRequest> {
    let path = crate::config::Config::dir().join("launch-request.txt");
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let text = text.trim();
    if let Some(v) = text.strip_prefix("view=") {
        Some(LaunchRequest::View(match v {
            "settings" => View::Settings,
            "clipboard" => View::Clipboard,
            _ => View::Home,
        }))
    } else if let Some(p) = text.strip_prefix("open=") {
        Some(LaunchRequest::Open(PathBuf::from(p)))
    } else {
        None
    }
}

struct AppToast {
    text: String,
    at: Instant,
    error: bool,
}

#[derive(Clone)]
struct ClipRow {
    id: u64,
    hash: u64,
    is_image: bool,
    preview: String,
    search: String,
    image_label: String,
    time_label: String,
    chars: usize,
    pinned: bool,
    thumb_dims: (u32, u32),
}

impl ClipRow {
    fn from_item(item: &ClipItem) -> Self {
        match &item.content {
            ClipContent::Text(t) => {
                let cleaned: String = t
                    .chars()
                    .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
                    .collect();
                let trimmed = cleaned.trim();
                let preview: String = trimmed.chars().take(220).collect();
                let search: String = t.chars().take(4000).collect::<String>().to_lowercase();
                Self {
                    id: item.id,
                    hash: item.hash,
                    is_image: false,
                    preview,
                    search,
                    image_label: String::new(),
                    time_label: item.time_label(),
                    chars: t.chars().count(),
                    pinned: item.pinned,
                    thumb_dims: (0, 0),
                }
            }
            ClipContent::Image {
                width,
                height,
                thumb_w,
                thumb_h,
                ..
            } => Self {
                id: item.id,
                hash: item.hash,
                is_image: true,
                preview: String::new(),
                search: format!("image {}x{} {} x {}", width, height, width, height),
                image_label: format!("{} × {} px", width, height),
                time_label: item.time_label(),
                chars: item.char_count(),
                pinned: item.pinned,
                thumb_dims: (*thumb_w, *thumb_h),
            },
        }
    }
}

/// Turns `LastSnap_2026-12-18_06-06-58.png` into a friendly `Today · 06:06`
/// label. Other file names are left untouched.
fn friendly_shot_name(name: &str, modified: SystemTime) -> String {
    if !name.starts_with("LastSnap_") {
        return name.to_string();
    }
    let dt: chrono::DateTime<chrono::Local> = modified.into();
    let today = chrono::Local::now().date_naive();
    let d = dt.date_naive();
    let time = dt.format("%H:%M").to_string();
    if d == today {
        format!("Today · {}", time)
    } else if Some(d) == today.pred_opt() {
        format!("Yesterday · {}", time)
    } else if d.format("%Y").to_string() == today.format("%Y").to_string() {
        format!("{} · {}", d.format("%b %-d"), time)
    } else {
        format!("{} · {}", d.format("%b %-d, %Y"), time)
    }
}

struct RecentShot {
    path: PathBuf,
    tex: TextureHandle,
    width: u32,
    height: u32,
    name: String,
    stamp: SystemTime,
}

struct ClipUi {
    search: ShapedInputState,
    filter: usize,
    selected: usize,
    focus_requested: bool,
    blocks: HashMap<u64, ShapedBlock>,
    thumbs: HashMap<(u64, u64), TextureHandle>,
    rows_version: u64,
    rows: Vec<ClipRow>,
    scroll_to_selected: bool,
}

impl ClipUi {
    fn new() -> Self {
        Self {
            search: ShapedInputState::new(),
            filter: 0,
            selected: 0,
            focus_requested: false,
            blocks: HashMap::new(),
            thumbs: HashMap::new(),
            rows_version: 0,
            rows: Vec::new(),
            scroll_to_selected: false,
        }
    }
}

struct PaletteState {
    input: ShapedInputState,
    selected: usize,
    target: isize,
    prev_view: View,
    prev_outer: Option<Rect>,
    prev_inner: Option<Rect>,
    was_maximized: bool,
    prev_visible: bool,
    opened_at: Instant,
    reveal: bool,
    last_query: String,
    prev_inner_size: Vec2,
    focus_requested: bool,
    scroll_to_selected: bool,
}

const HK_CAPTURE: usize = 0;
const HK_PALETTE: usize = 1;
const HK_PRINT: usize = 2;
static HOTKEY_IDS: [AtomicU32; 3] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];

struct Hotkeys {
    manager: GlobalHotKeyManager,
    printscreen: HotKey,
    capture_ok: bool,
    palette_ok: bool,
    printscreen_ok: bool,
}

impl Hotkeys {
    fn new(config: &Config) -> Option<Self> {
        let capture = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyS);
        let palette = HotKey::new(Some(Modifiers::CONTROL | Modifiers::SHIFT), Code::KeyV);
        let printscreen = HotKey::new(None, Code::PrintScreen);
        HOTKEY_IDS[HK_CAPTURE].store(capture.id(), Ordering::SeqCst);
        HOTKEY_IDS[HK_PALETTE].store(palette.id(), Ordering::SeqCst);
        HOTKEY_IDS[HK_PRINT].store(printscreen.id(), Ordering::SeqCst);

        GlobalHotKeyEvent::set_event_handler(Some(|event: GlobalHotKeyEvent| {
            if event.state() != GHotKeyState::Pressed {
                return;
            }
            let id = event.id();
            if id == HOTKEY_IDS[HK_CAPTURE].load(Ordering::Relaxed)
                || id == HOTKEY_IDS[HK_PRINT].load(Ordering::Relaxed)
            {
                events::send(AppEvent::Capture);
            } else if id == HOTKEY_IDS[HK_PALETTE].load(Ordering::Relaxed) {
                events::send(AppEvent::CtrlV);
            }
        }));

        let manager = GlobalHotKeyManager::new().ok()?;
        let capture_ok = manager.register(capture).is_ok();
        let palette_ok = manager.register(palette).is_ok();
        let printscreen_ok = if config.printscreen_capture {
            manager.register(printscreen).is_ok()
        } else {
            false
        };
        Some(Self {
            manager,
            printscreen,
            capture_ok,
            palette_ok,
            printscreen_ok,
        })
    }

    fn set_printscreen(&mut self, enabled: bool) {
        self.printscreen_ok = if enabled {
            self.manager.register(self.printscreen).is_ok()
        } else {
            let _ = self.manager.unregister(self.printscreen);
            false
        };
    }
}

// ---------------------------------------------------------------------------
// The app
// ---------------------------------------------------------------------------

pub struct LastSnapApp {
    config: Config,
    pal: Palette,
    view: View,
    renderer: TextRenderer,
    clipboard: Arc<Mutex<ClipboardStore>>,
    monitor: Option<ClipboardMonitor>,
    clip_dirty: Arc<AtomicBool>,
    clip_ui: ClipUi,
    hook: Option<CtrlVHook>,
    ocr_langs: Vec<OcrLanguage>,
    editor: Option<EditorState>,
    capturing: bool,
    capture_restore: bool,
    recent: Vec<RecentShot>,
    recent_scanned: Instant,
    palette: Option<PaletteState>,
    hotkeys: Option<Hotkeys>,
    quitting: bool,
    toast: Option<AppToast>,
    frame_count: u64,
    /// Set for `--background` launches so the window is parked before its
    /// first visible frame, leaving LastSnap quietly in the tray.
    ensure_hidden: bool,
    /// Geometry to apply the next time the parked window is brought back on
    /// screen. Viewport commands are never sent while parked, because they
    /// would move the window back on screen.
    pending_geom: Option<RestoreGeom>,
}

#[derive(Clone, Copy)]
struct RestoreGeom {
    inner: Vec2,
    pos: Option<Pos2>,
    maximized: bool,
}

impl LastSnapApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let ctx = &cc.egui_ctx;
        let config = Config::load();
        let pal = theme::apply_theme(ctx, config.theme);
        let _ = UI_WAKE.set(ctx.clone());

        let (tx, rx) = unbounded::<CaptureOutcome>();
        let _ = CAPTURE_TX.set(tx);
        let _ = CAPTURE_RX.set(rx);

        let clipboard = Arc::new(Mutex::new(ClipboardStore::new(
            config.history_limit,
            config.image_history_limit,
        )));
        let monitor = start_monitor(clipboard.clone());
        let clip_changes = monitor.changes.clone();
        let clip_dirty = Arc::new(AtomicBool::new(false));
        {
            // Wake the idle UI whenever the monitor captures a new clip.
            let rx = clip_changes.clone();
            let dirty = clip_dirty.clone();
            std::thread::Builder::new()
                .name("lastsnap-clip-wake".into())
                .spawn(move || {
                    while rx.recv().is_ok() {
                        dirty.store(true, Ordering::SeqCst);
                        wake();
                    }
                })
                .ok();
        }

        let ocr_langs = ocr::available_languages();
        let hotkeys = Hotkeys::new(&config);
        let hook = if config.replace_ctrl_v {
            CtrlVHook::start()
        } else {
            None
        };

        let args: Vec<String> = std::env::args().skip(1).collect();
        let start_background = args.iter().any(|a| a == "--background");
        let mut app = Self {
            config,
            pal,
            view: View::Home,
            renderer: TextRenderer::new(),
            clipboard,
            monitor: Some(monitor),
            clip_dirty,
            clip_ui: ClipUi::new(),
            hook,
            ocr_langs,
            editor: None,
            capturing: false,
            capture_restore: false,
            recent: Vec::new(),
            recent_scanned: Instant::now() - Duration::from_secs(30),
            palette: None,
            hotkeys,
            quitting: false,
            toast: None,
            frame_count: 0,
            ensure_hidden: start_background,
            pending_geom: None,
        };

        if let Some(hk) = &app.hotkeys {
            if !hk.capture_ok {
                app.set_toast("Ctrl+Shift+S is already taken by another app", true);
            } else if !hk.palette_ok {
                app.set_toast("Ctrl+Shift+V is already taken by another app", true);
            }
        }

        // Command line: `--view=clipboard|settings|home`, `--open <image>`
        // and `--background` (start quietly in the tray).
        let mut i = 0;
        while i < args.len() {
            let a = &args[i];
            if let Some(v) = a.strip_prefix("--view=") {
                match v {
                    "clipboard" => app.view = View::Clipboard,
                    "settings" => app.view = View::Settings,
                    _ => app.view = View::Home,
                }
            } else if a == "--open" {
                if let Some(path) = args.get(i + 1) {
                    app.open_path(ctx, Path::new(path));
                    i += 1;
                }
            } else if a == "--clipboard" {
                app.view = View::Clipboard;
            } else if a == "--settings" {
                app.view = View::Settings;
            } else if !a.starts_with('-') && Path::new(a).is_file() {
                app.open_path(ctx, Path::new(a));
            }
            i += 1;
        }
        if app.view == View::Clipboard {
            app.clip_ui.focus_requested = true;
        }
        if app.ensure_hidden {
            // eframe with the glow backend can ignore `with_visible(false)`
            // and show the window on its first frame. Park it right away;
            // the same off-screen parking used by "close to tray" keeps the
            // UI loop and global hotkeys alive without showing anything.
            platform::hide_main_window();
        }

        app.refresh_recent(ctx);
        ctx.request_repaint();
        app
    }

    fn save_config(&self) {
        if let Err(e) = self.config.save() {
            let _ = e;
        }
    }

    fn set_toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(AppToast {
            text: text.into(),
            at: Instant::now(),
            error,
        });
    }

    fn refresh_clip_rows(&mut self, ctx: &Context) {
        let (version, items) = {
            let guard = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
            (guard.version(), guard.items.clone())
        };
        if version == self.clip_ui.rows_version {
            return;
        }
        self.clip_ui.rows_version = version;
        self.clip_ui.rows = items.iter().map(ClipRow::from_item).collect();
        // Cache thumbnails for images.
        for item in &items {
            if let ClipContent::Image {
                thumb,
                thumb_w,
                thumb_h,
                ..
            } = &item.content
            {
                let key = (item.id, item.hash);
                if !thumb.is_empty() && !self.clip_ui.thumbs.contains_key(&key) {
                    if let Some(tex) = rgba_texture(
                        ctx,
                        format!("ls-clip-thumb-{}-{}", key.0, key.1),
                        *thumb_w,
                        *thumb_h,
                        thumb,
                    ) {
                        self.clip_ui.thumbs.insert(key, tex);
                    }
                }
            }
        }
        // Drop caches for items that no longer exist.
        let live: std::collections::HashSet<u64> = items.iter().map(|i| i.id).collect();
        self.clip_ui.blocks.retain(|id, _| live.contains(id));
        let keys: std::collections::HashSet<(u64, u64)> = items
            .iter()
            .map(|i| (i.id, i.hash))
            .collect();
        self.clip_ui.thumbs.retain(|k, _| keys.contains(k));
        let n = self.filtered_rows().len();
        if self.clip_ui.selected >= n {
            self.clip_ui.selected = n.saturating_sub(1);
        }
    }

    fn filtered_rows(&self) -> Vec<usize> {
        let q = self.clip_ui.search.text.trim().to_lowercase();
        let filter = self.clip_ui.filter;
        let mut out = Vec::new();
        for (i, row) in self.clip_ui.rows.iter().enumerate() {
            let pass_kind = match filter {
                1 => !row.is_image,
                2 => row.is_image,
                3 => row.pinned,
                _ => true,
            };
            if !pass_kind {
                continue;
            }
            if !q.is_empty() && !row.search.contains(&q) {
                continue;
            }
            out.push(i);
        }
        out
    }

    fn refresh_recent(&mut self, ctx: &Context) {
        self.recent_scanned = Instant::now();
        let dir = self.config.save_dir_path();
        let Ok(read) = std::fs::read_dir(&dir) else {
            self.recent.clear();
            return;
        };
        let mut files: Vec<(PathBuf, SystemTime)> = Vec::new();
        for entry in read.flatten() {
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_lowercase())
                .unwrap_or_default();
            if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "bmp") {
                continue;
            }
            let meta = entry.metadata().ok();
            let modified = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            files.push((path, modified));
        }
        files.sort_by(|a, b| b.1.cmp(&a.1));
        files.truncate(8);

        let mut out = Vec::new();
        for (path, modified) in files {
            let raw_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Capture");
            let name = friendly_shot_name(raw_name, modified);
            if let Some(existing) = self.recent.iter().find(|r| r.path == path) {
                if existing.stamp == modified {
                    out.push(RecentShot {
                        path: existing.path.clone(),
                        tex: existing.tex.clone(),
                        width: existing.width,
                        height: existing.height,
                        name: existing.name.clone(),
                        stamp: existing.stamp,
                    });
                    continue;
                }
            }
            let Ok(img) = image::open(&path) else {
                continue;
            };
            let (w, h) = (img.width(), img.height());
            let thumb = img.thumbnail(520, 340).to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [thumb.width() as usize, thumb.height() as usize],
                thumb.as_raw(),
            );
            let key = format!(
                "ls-recent-{:x}",
                (path.to_string_lossy().len() as u64)
                    ^ modified
                        .duration_since(SystemTime::UNIX_EPOCH)
                        .map(|d| d.as_nanos() as u64)
                        .unwrap_or(0)
            );
            let tex = ctx.load_texture(key, color, TextureOptions::LINEAR);
            out.push(RecentShot {
                path,
                tex,
                width: w,
                height: h,
                name,
                stamp: modified,
            });
        }
        self.recent = out;
    }

    fn open_editor(&mut self, ctx: &Context, image: image::RgbaImage, title: &str) {
        let doc = Document::new(image, title);
        let ed = EditorState::new(ctx, doc, &mut self.renderer, &self.config, &self.ocr_langs);
        self.editor = Some(ed);
        self.view = View::Editor;
        self.refresh_recent(ctx);
        ctx.request_repaint();
    }

    fn open_path(&mut self, ctx: &Context, path: &Path) {
        match image::open(path) {
            Ok(img) => {
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Image")
                    .to_string();
                self.open_editor(ctx, img.to_rgba8(), &name);
            }
            Err(e) => {
                self.set_toast(format!("Could not open image: {}", e), true);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Event handling
    // -----------------------------------------------------------------------

    fn handle_event(&mut self, ctx: &Context, ev: AppEvent) {
        crate::debug_log(&format!("event {:?}", ev));
        match ev {
            AppEvent::Show => {
                let request = take_launch_request();
                if self.palette.is_some() {
                    self.close_palette(ctx, false, None);
                    if request.is_none() {
                        return;
                    }
                }
                self.reveal_main(ctx);
                match request {
                    Some(LaunchRequest::View(v)) => {
                        self.view = v;
                        if v == View::Clipboard {
                            self.clip_ui.focus_requested = true;
                        }
                    }
                    Some(LaunchRequest::Open(p)) => self.open_path(ctx, &p),
                    None => {}
                }
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                ctx.request_repaint();
            }
            AppEvent::Capture => {
                if self.palette.is_some() {
                    self.close_palette(ctx, false, None);
                }
                self.start_capture(ctx);
            }
            AppEvent::Clipboard => {
                if self.palette.is_some() {
                    self.close_palette(ctx, false, None);
                    return;
                }
                self.reveal_main(ctx);
                self.view = View::Clipboard;
                self.clip_ui.focus_requested = true;
                ctx.request_repaint();
            }
            AppEvent::Settings => {
                if self.palette.is_some() {
                    self.close_palette(ctx, false, None);
                    return;
                }
                self.reveal_main(ctx);
                self.view = View::Settings;
                ctx.request_repaint();
            }
            AppEvent::CtrlV => {
                if self.palette.is_some() {
                    return;
                }
                let fg = platform::foreground_hwnd();
                let target = if fg != 0 && fg != platform::main_hwnd() {
                    fg
                } else {
                    platform::last_external_hwnd()
                };
                self.open_palette(ctx, target);
            }
            AppEvent::Quit => {
                self.quitting = true;
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
    }

    fn poll_capture(&mut self, ctx: &Context) {
        let Some(rx) = capture_receiver() else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(CaptureOutcome::Captured { image, .. }) => {
                    crate::debug_log(&format!("poll_capture: captured {}x{}", image.width(), image.height()));
                    self.capturing = false;
                    self.open_editor(ctx, image, "Region capture");
                    self.reveal_main(ctx);
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    ctx.request_repaint();
                }
                Ok(CaptureOutcome::Cancelled) => {
                    crate::debug_log("poll_capture: cancelled");
                    self.capturing = false;
                    if self.capture_restore {
                        self.reveal_main(ctx);
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    ctx.request_repaint();
                }
                Ok(CaptureOutcome::Failed(err)) => {
                    self.capturing = false;
                    if self.capture_restore {
                        self.reveal_main(ctx);
                        ctx.send_viewport_cmd(ViewportCommand::Focus);
                    }
                    self.set_toast(format!("Capture failed: {}", err), true);
                    ctx.request_repaint();
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
    }

    fn poll_clipboard(&mut self, ctx: &Context) {
        let got = self.clip_dirty.swap(false, Ordering::SeqCst);
        if !got {
            return;
        }
        self.refresh_clip_rows(ctx);
        if self.view == View::Clipboard {
            let n = self.filtered_rows().len();
            if self.clip_ui.selected >= n {
                self.clip_ui.selected = n.saturating_sub(1);
            }
        }
        ctx.request_repaint();
    }

    fn start_capture(&mut self, _ctx: &Context) {
        if self.capturing {
            return;
        }
        self.capturing = true;
        self.capture_restore = platform::main_window_visible();
        crate::debug_log(&format!("start_capture restore={}", self.capture_restore));
        platform::hide_main_window();
        std::thread::Builder::new()
            .name("lastsnap-capture".into())
            .spawn(move || {
                // Give the compositor a moment to finish parking our window.
                std::thread::sleep(Duration::from_millis(120));
                let outcome = (|| -> CaptureOutcome {
                    crate::debug_log("capture: capturing screen");
                    let cap = match platform::capture_virtual_screen() {
                        Ok(c) => c,
                        Err(e) => return CaptureOutcome::Failed(e.to_string()),
                    };
                    crate::debug_log("capture: showing overlay");
                    let sel = platform::select_region(&cap);
                    crate::debug_log(&format!("capture: overlay closed ok={}", sel.is_ok()));
                    match sel {
                        Ok(Some(region)) => {
                            let width = region.width.max(0) as u32;
                            let height = region.height.max(0) as u32;
                            CaptureOutcome::Captured {
                                image: region.to_rgba_image(),
                                width,
                                height,
                            }
                        }
                        Ok(None) => CaptureOutcome::Cancelled,
                        Err(e) => CaptureOutcome::Failed(e.to_string()),
                    }
                })();
                if let Some(tx) = capture_sender() {
                    let _ = tx.send(outcome);
                }
                crate::debug_log("capture: outcome sent");
                wake();
            })
            .ok();
    }

    // -----------------------------------------------------------------------
    // Palette (Ctrl+V)
    // -----------------------------------------------------------------------

    fn open_palette(&mut self, ctx: &Context, target: isize) {
        if self.palette.is_some() || self.capturing {
            return;
        }
        let (outer, inner, maximized) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.outer_rect,
                vp.inner_rect,
                vp.maximized.unwrap_or(false),
            )
        });
        // A pending geometry means the window is parked: its live size may
        // still be the palette's, so reuse the saved geometry instead.
        let pending = self.pending_geom.take();
        let prev_visible = pending.is_none() && platform::main_window_visible();
        let prev_view = self.view;
        let w = 700.0_f32;
        let h = 548.0_f32;
        let outer = outer.unwrap_or(Rect::from_min_size(pos2(240.0, 140.0), vec2(1180.0, 780.0)));
        let ppp = ctx.pixels_per_point().max(0.5);
        let monitor = ctx
            .input(|i| i.viewport().monitor_size)
            .unwrap_or(vec2(1920.0, 1080.0));
        let (mx, my, mw, mh) = platform::cursor_monitor_work_area()
            .map(|(x, y, mw, mh)| {
                (
                    x as f32 / ppp,
                    y as f32 / ppp,
                    mw as f32 / ppp,
                    mh as f32 / ppp,
                )
            })
            .unwrap_or((0.0, 0.0, monitor.x, monitor.y));
        let pos = pos2(
            (mx + (mw - w) * 0.5).clamp(mx + 8.0, (mx + mw - w - 8.0).max(mx + 8.0)),
            (my + (mh - h) * 0.34).clamp(my + 8.0, (my + mh - h - 8.0).max(my + 8.0)),
        );

        if self.clip_ui.rows_version == 0 {
            self.refresh_clip_rows(ctx);
        }

        let mut input = ShapedInputState::new();
        input.clear();

        let prev_inner_size = pending
            .map(|g| g.inner)
            .or_else(|| inner.map(|r| r.size()))
            .unwrap_or(vec2(1180.0, 780.0));
        let prev_outer_rect = Rect::from_min_size(
            pending.and_then(|g| g.pos).unwrap_or(outer.min),
            prev_inner_size,
        );
        let prev_was_maximized = pending.map(|g| g.maximized).unwrap_or(maximized);
        self.palette = Some(PaletteState {
            input,
            selected: 0,
            target,
            prev_view,
            prev_outer: Some(prev_outer_rect),
            prev_inner: Some(Rect::from_min_size(pos2(0.0, 0.0), prev_inner_size)),
            was_maximized: prev_was_maximized,
            prev_visible,
            opened_at: Instant::now(),
            reveal: true,
            last_query: String::new(),
            prev_inner_size,
            focus_requested: true,
            scroll_to_selected: false,
        });
        use egui::viewport::WindowLevel;
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::AlwaysOnTop));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(480.0, 360.0)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(vec2(w, h)));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        if !prev_visible {
            platform::show_main_window();
        }
        ctx.request_repaint_after(Duration::from_millis(45));
    }

    fn tick_palette(&mut self, ctx: &Context) {
        let Some(p) = self.palette.as_mut() else {
            return;
        };
        if p.reveal {
            if p.opened_at.elapsed() >= Duration::from_millis(45) {
                p.reveal = false;
                p.focus_requested = true;
                p.opened_at = Instant::now() - Duration::from_millis(10);
                platform::show_main_window();
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                ctx.request_repaint();
            } else {
                ctx.request_repaint_after(Duration::from_millis(20));
                return;
            }
        }
        // Dismiss when the window loses focus (like a native popup).
        let focused = ctx.input(|i| i.viewport().focused);
        if focused == Some(false) && p.opened_at.elapsed() > Duration::from_millis(260) {
            self.close_palette(ctx, false, None);
            return;
        }
        // Screenshot helper: if the editor is not open yet, nothing else to do.
        ctx.request_repaint_after(Duration::from_millis(120));
    }

    fn close_palette(&mut self, ctx: &Context, paste: bool, paste_id: Option<u64>) {
        let Some(p) = self.palette.take() else {
            return;
        };
        self.view = p.prev_view;
        if paste {
            if let Some(id) = paste_id {
                let mut guard = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                let _ = guard.paste_item(id);
                guard.touch();
            }
        }
        // Restore geometry for the next time the main window is used.
        let inner_size = p
            .prev_inner
            .map(|r| r.size())
            .unwrap_or(p.prev_inner_size);
        let geom = RestoreGeom {
            inner: vec2(inner_size.x.max(960.0), inner_size.y.max(640.0)),
            pos: p.prev_outer.map(|o| o.min),
            maximized: p.was_maximized,
        };
        use egui::viewport::WindowLevel;
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(WindowLevel::Normal));
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(960.0, 640.0)));

        if paste {
            // Focus the target window and park ourselves. The saved geometry
            // is only applied the next time the main window is shown, so no
            // viewport command can pull the parked window back on screen.
            self.pending_geom = Some(geom);
            platform::paste_into_window(p.target);
        } else if p.prev_visible {
            self.apply_restore_geom(ctx, &geom);
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        } else {
            if p.target != 0 && p.target != platform::main_hwnd() {
                platform::focus_window(p.target);
            }
            platform::hide_main_window();
            self.pending_geom = Some(geom);
        }
        self.refresh_clip_rows(ctx);
        ctx.request_repaint();
    }

    fn apply_restore_geom(&self, ctx: &Context, geom: &RestoreGeom) {
        ctx.send_viewport_cmd(ViewportCommand::MinInnerSize(vec2(960.0, 640.0)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(geom.inner));
        if let Some(pos) = geom.pos {
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos));
        }
        if geom.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
    }

    /// Bring the main window on screen, first applying any geometry that was
    /// deferred while the window was parked off-screen.
    fn reveal_main(&mut self, ctx: &Context) {
        crate::debug_log(&format!("reveal_main pending={}", self.pending_geom.is_some()));
        if let Some(geom) = self.pending_geom.take() {
            self.apply_restore_geom(ctx, &geom);
        }
        platform::show_main_window();
    }

    // -----------------------------------------------------------------------
    // Frame
    // -----------------------------------------------------------------------

    fn show_editor_view(&mut self, ui: &mut Ui, ctx: &Context) {
        let Some(ed) = self.editor.as_mut() else {
            self.view = View::Home;
            return;
        };
        let action = {
            let clipboard = self.clipboard.clone();
            let mut guard = clipboard.lock().unwrap_or_else(|e| e.into_inner());
            show_editor(
                ui,
                ctx,
                &self.pal,
                ed,
                &mut self.renderer,
                &self.config,
                &self.ocr_langs,
                &mut guard,
            )
        };
        if action.close {
            self.editor = None;
            self.view = View::Home;
            self.refresh_recent(ctx);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WinBtn {
    Minimize,
    Maximize,
    Restore,
    Close,
}

fn win_button(ui: &mut Ui, pal: &Palette, kind: WinBtn, tooltip: &str) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(40.0, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let painter = ui.painter();
    if hovered || pressed {
        let fill = if kind == WinBtn::Close {
            if pressed {
                Color32::from_rgb(196, 43, 38)
            } else {
                Color32::from_rgb(232, 62, 54)
            }
        } else if pressed {
            pal.active
        } else {
            pal.hover
        };
        painter.rect_filled(rect, CornerRadius::same(9), fill);
    }
    let fg = if kind == WinBtn::Close && (hovered || pressed) {
        Color32::from_rgb(255, 255, 255)
    } else if hovered {
        pal.text
    } else {
        pal.text_secondary
    };
    let c = rect.center();
    let stroke = Stroke::new(1.25_f32, fg);
    match kind {
        WinBtn::Minimize => {
            painter.line_segment([pos2(c.x - 5.0, c.y + 0.5), pos2(c.x + 5.0, c.y + 0.5)], stroke);
        }
        WinBtn::Maximize => {
            let r = Rect::from_center_size(c, vec2(10.0, 10.0));
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        WinBtn::Restore => {
            let back = Rect::from_min_size(pos2(c.x - 3.5, c.y - 5.0), vec2(8.0, 8.0));
            painter.rect_stroke(back, CornerRadius::same(2), stroke, StrokeKind::Inside);
            let front = Rect::from_min_size(pos2(c.x - 5.0, c.y - 3.0), vec2(8.0, 8.0));
            painter.rect_filled(front, CornerRadius::same(2), pal.bg);
            painter.rect_stroke(front, CornerRadius::same(2), stroke, StrokeKind::Inside);
        }
        WinBtn::Close => {
            painter.line_segment([pos2(c.x - 4.6, c.y - 4.6), pos2(c.x + 4.6, c.y + 4.6)], stroke);
            painter.line_segment([pos2(c.x + 4.6, c.y - 4.6), pos2(c.x - 4.6, c.y + 4.6)], stroke);
        }
    }
    if tooltip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tooltip)
    }
}

fn nav_tab(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    icon: Icon,
    active: bool,
    count: Option<usize>,
) -> Response {
    let font = semibold(13.0);
    let gal = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.text);
    let count_text = count.filter(|c| *c > 0).map(|c| c.to_string());
    let count_gal = count_text
        .as_ref()
        .map(|c| ui.painter().layout_no_wrap(c.clone(), mono(10.5), pal.text_secondary));
    let mut w = 11.0 + 15.0 + 7.0 + gal.size().x + 12.0;
    if let Some(cg) = &count_gal {
        w += cg.size().x + 13.0;
    }
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 32.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    if active {
        painter.rect_filled(rect, CornerRadius::same(10), pal.panel_soft);
        painter.rect_stroke(
            rect,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
    } else if resp.hovered() {
        painter.rect_filled(rect, CornerRadius::same(10), pal.hover);
    }
    let fg = if active {
        pal.text
    } else if resp.hovered() {
        pal.text
    } else {
        pal.text_secondary
    };
    let icon_rect = Rect::from_center_size(pos2(rect.left() + 18.5, rect.center().y), vec2(15.0, 15.0));
    paint_icon(painter, icon_rect, icon, fg, if active { pal.panel_soft } else { pal.bg });
    painter.galley(
        pos2(rect.left() + 33.0, rect.center().y - gal.size().y * 0.5),
        gal,
        fg,
    );
    if let Some(cg) = count_gal {
        let cw = cg.size().x + 11.0;
        let cr = Rect::from_center_size(
            pos2(rect.right() - 9.0 - cw * 0.5, rect.center().y),
            vec2(cw, 17.0),
        );
        painter.rect_filled(
            cr,
            CornerRadius::same(8),
            if active { pal.bg } else { pal.panel_soft },
        );
        painter.galley(
            pos2(cr.center().x - cg.size().x * 0.5, cr.center().y - cg.size().y * 0.5),
            cg,
            pal.text_secondary,
        );
    }
    resp
}

impl LastSnapApp {
    fn show_titlebar(&mut self, ui: &mut Ui, ctx: &Context, rect: Rect) {
        let pal = self.pal;
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let drag = ui.interact(rect, ui.id().with("ls-titlebar-drag"), Sense::click_and_drag());
        if drag.double_clicked() {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }
        if drag.drag_started_by(egui::PointerButton::Primary) {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let inner = Rect::from_min_max(
            pos2(rect.left() + 14.0, rect.top()),
            pos2(rect.right() - 10.0, rect.bottom()),
        );
        let clip_count = self.clip_ui.rows.len();
        let mut nav_to: Option<View> = None;
        let mut toggle_theme = false;
        let mut win_action: Option<WinBtn> = None;

        ui.scope_builder(
            UiBuilder::new()
                .max_rect(inner)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.set_clip_rect(rect);
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);

                // Brand mark + name.
                let (logo_rect, _) = ui.allocate_exact_size(vec2(23.0, 23.0), Sense::hover());
                paint_logo(ui.painter(), logo_rect, &pal);
                ui.add_space(8.0);
                ui.label(RichText::new("LastSnap").font(theme::bold(15.5)).color(pal.text));
                ui.add_space(22.0);

                // Navigation.
                ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                if nav_tab(ui, &pal, "Home", Icon::Capture, self.view == View::Home, None).clicked() {
                    nav_to = Some(View::Home);
                }
                if nav_tab(
                    ui,
                    &pal,
                    "Clipboard",
                    Icon::Clipboard,
                    self.view == View::Clipboard,
                    Some(clip_count),
                )
                .clicked()
                {
                    nav_to = Some(View::Clipboard);
                }
                if nav_tab(ui, &pal, "Settings", Icon::Settings, self.view == View::Settings, None).clicked() {
                    nav_to = Some(View::Settings);
                }
                if self.view == View::Editor {
                    if nav_tab(ui, &pal, "Editor", Icon::Pen, true, None).clicked() {
                        // already active
                    }
                }

                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(2.0, 0.0);
                    if win_button(ui, &pal, WinBtn::Close, "Close").clicked() {
                        win_action = Some(WinBtn::Close);
                    }
                    let (max_btn, max_tip) = if maximized {
                        (WinBtn::Restore, "Restore")
                    } else {
                        (WinBtn::Maximize, "Maximize")
                    };
                    if win_button(ui, &pal, max_btn, max_tip).clicked() {
                        win_action = Some(max_btn);
                    }
                    if win_button(ui, &pal, WinBtn::Minimize, "Minimize").clicked() {
                        win_action = Some(WinBtn::Minimize);
                    }
                    ui.add_space(6.0);
                    let (r, _) = ui.allocate_exact_size(vec2(1.0, 18.0), Sense::hover());
                    ui.painter().vline(
                        r.center().x,
                        r.y_range(),
                        Stroke::new(1.0_f32, pal.border),
                    );
                    ui.add_space(6.0);
                    let theme_icon = if pal.is_dark { Icon::Sun } else { Icon::Moon };
                    let theme_tip = if pal.is_dark {
                        "Switch to light theme"
                    } else {
                        "Switch to dark theme"
                    };
                    if icon_button(ui, &pal, theme_icon, false, 32.0, theme_tip).clicked() {
                        toggle_theme = true;
                    }
                });
            },
        );

        if toggle_theme {
            self.config.theme = match self.config.theme {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            self.pal = theme::apply_theme(ctx, self.config.theme);
            self.save_config();
            ctx.request_repaint();
        }
        if let Some(v) = nav_to {
            if v != self.view {
                if self.view == View::Editor {
                    self.editor = None;
                }
                self.view = v;
                match v {
                    View::Clipboard => {
                        self.clip_ui.focus_requested = true;
                        self.refresh_clip_rows(ctx);
                    }
                    View::Home => {
                        self.recent_scanned = Instant::now() - Duration::from_secs(10);
                        self.refresh_recent(ctx);
                    }
                    _ => {}
                }
                ctx.request_repaint();
            }
        }
        if let Some(btn) = win_action {
            match btn {
                WinBtn::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                WinBtn::Maximize => ctx.send_viewport_cmd(ViewportCommand::Maximized(true)),
                WinBtn::Restore => ctx.send_viewport_cmd(ViewportCommand::Maximized(false)),
                WinBtn::Close => {
                    if self.config.close_to_tray && !self.quitting {
                        platform::hide_main_window();
                    } else {
                        self.quitting = true;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                }
            }
        }
    }

    fn show_resize_grips(&mut self, ui: &mut Ui, ctx: &Context, full: Rect) {
        let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        if maximized {
            return;
        }
        use egui::viewport::ResizeDirection as Dir;
        let t = 5.0_f32;
        let c = 14.0_f32;
        let grips: [(Rect, Dir, CursorIcon, u8); 8] = [
            (
                Rect::from_min_max(pos2(full.left(), full.top()), pos2(full.right() - c, full.top() + t)),
                Dir::North,
                CursorIcon::ResizeVertical,
                0,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.bottom() - t), pos2(full.right() - c, full.bottom())),
                Dir::South,
                CursorIcon::ResizeVertical,
                1,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.top() + c), pos2(full.left() + t, full.bottom() - c)),
                Dir::West,
                CursorIcon::ResizeHorizontal,
                2,
            ),
            (
                Rect::from_min_max(pos2(full.right() - t, full.top() + c), pos2(full.right(), full.bottom() - c)),
                Dir::East,
                CursorIcon::ResizeHorizontal,
                3,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.top()), pos2(full.left() + c, full.top() + c)),
                Dir::NorthWest,
                CursorIcon::ResizeNwSe,
                4,
            ),
            (
                Rect::from_min_max(pos2(full.right() - c, full.top()), pos2(full.right(), full.top() + c)),
                Dir::NorthEast,
                CursorIcon::ResizeNeSw,
                5,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.bottom() - c), pos2(full.left() + c, full.bottom())),
                Dir::SouthWest,
                CursorIcon::ResizeNeSw,
                6,
            ),
            (
                Rect::from_min_max(pos2(full.right() - c, full.bottom() - c), pos2(full.right(), full.bottom())),
                Dir::SouthEast,
                CursorIcon::ResizeNwSe,
                7,
            ),
        ];
        for (rect, dir, cursor, idx) in grips {
            let resp = ui
                .interact(rect, ui.id().with(("ls-grip", idx)), Sense::drag())
                .on_hover_cursor(cursor);
            if resp.drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::BeginResize(dir));
            }
        }
    }

    fn show_toast(&mut self, ui: &mut Ui, ctx: &Context, full: Rect) {
        let Some(toast) = &self.toast else {
            return;
        };
        let age = toast.at.elapsed();
        let life = Duration::from_millis(2600);
        if age > life {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after((life.saturating_sub(age)).min(Duration::from_millis(200)));
        let pal = self.pal;
        let painter = ui.painter_at(full);
        let t = (age.as_secs_f32() * 7.0).min(1.0);
        let rise = (1.0 - t) * 8.0;
        let font = semibold(12.5);
        let gal = painter.layout_no_wrap(toast.text.clone(), font, pal.inverse_text);
        let tw = gal.size().x + 52.0;
        let tr = Rect::from_center_size(
            pos2(full.center().x, full.bottom() - 42.0 + rise),
            vec2(tw.max(120.0), 38.0),
        );
        painter.rect_filled(
            tr.expand(4.0),
            CornerRadius::same(23),
            Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 90 } else { 26 }),
        );
        painter.rect_filled(tr, CornerRadius::same(19), pal.inverse_bg);
        let icon_rect = Rect::from_center_size(pos2(tr.left() + 22.0, tr.center().y), vec2(15.0, 15.0));
        paint_icon(
            &painter,
            icon_rect,
            if toast.error { Icon::Close } else { Icon::Check },
            if toast.error { Color32::from_rgb(255, 120, 110) } else { pal.inverse_text },
            pal.inverse_bg,
        );
        painter.galley(
            pos2(tr.left() + 38.0, tr.center().y - gal.size().y * 0.5),
            gal,
            pal.inverse_text,
        );
    }
}

impl eframe::App for LastSnapApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.frame_count = self.frame_count.wrapping_add(1);
        if self.ensure_hidden {
            // Fallback in case the window handle was not ready during new().
            self.ensure_hidden = false;
            platform::hide_main_window();
        }

        for ev in drain_events() {
            self.handle_event(ctx, ev);
        }
        self.poll_capture(ctx);
        self.poll_clipboard(ctx);
        self.tick_palette(ctx);

        if self.view == View::Home
            && self.palette.is_none()
            && self.recent_scanned.elapsed() > Duration::from_millis(2500)
        {
            self.refresh_recent(ctx);
        }
        if self.view == View::Editor && self.editor.is_none() {
            self.view = View::Home;
        }
        if self.view == View::Clipboard && self.palette.is_none() {
            self.refresh_clip_rows(ctx);
        }

        let pal = self.pal;
        let bg = pal.bg;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(bg))
            .show(ctx, |ui| {
                let full = ui.max_rect();
                ui.painter().rect_filled(full, 0, bg);

                if self.palette.is_some() {
                    self.show_palette(ui, ctx);
                } else {
                    let title_h = 48.0_f32;
                    let title_rect = Rect::from_min_size(full.min, vec2(full.width(), title_h));
                    self.show_titlebar(ui, ctx, title_rect);

                    let content =
                        Rect::from_min_max(pos2(full.min.x, full.min.y + title_h), full.max);
                    ui.scope_builder(
                        UiBuilder::new()
                            .max_rect(content)
                            .layout(Layout::top_down(Align::LEFT)),
                        |ui| {
                            ui.set_clip_rect(content);
                            ui.painter().hline(
                                content.x_range(),
                                content.top() + 0.5,
                                Stroke::new(1.0_f32, pal.border),
                            );
                            match self.view {
                                View::Home => self.show_home(ui, ctx),
                                View::Clipboard => self.show_clipboard(ui, ctx),
                                View::Settings => self.show_settings(ui, ctx),
                                View::Editor => self.show_editor_view(ui, ctx),
                            }
                        },
                    );
                    self.show_resize_grips(ui, ctx, full);
                }

                if self.view != View::Editor || self.toast.is_some() {
                    self.show_toast(ui, ctx, full);
                }
                ui.painter().rect_stroke(
                    full.shrink(0.5),
                    0,
                    Stroke::new(1.0_f32, pal.border),
                    StrokeKind::Inside,
                );
            });

        if ctx.input(|i| i.viewport().close_requested()) {
            crate::debug_log(&format!("close_requested quitting={} tray={}", self.quitting, self.config.close_to_tray));
            if !self.quitting && self.config.close_to_tray {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                platform::hide_main_window();
            } else {
                self.quitting = true;
            }
        }
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        eprintln!("[exit] on_exit frame={} view={:?}", self.frame_count, self.view);
        crate::debug_log("on_exit");
        if let Some(mut hook) = self.hook.take() {
            hook.stop();
        }
        if let Some(mut monitor) = self.monitor.take() {
            monitor.stop();
        }
        tray::stop();
        self.save_config();
    }
}

// ---------------------------------------------------------------------------
// Home view
// ---------------------------------------------------------------------------

fn eyebrow_pill(ui: &mut Ui, pal: &Palette, text: &str) -> Response {
    let gal = ui
        .painter()
        .layout_no_wrap(text.to_string(), semibold(10.5), pal.text_secondary);
    let w = gal.size().x + 36.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 26.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(13), pal.panel_soft);
    p.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    p.circle_filled(pos2(rect.left() + 14.0, rect.center().y), 3.0, pal.text);
    p.galley(
        pos2(rect.left() + 24.0, rect.center().y - gal.size().y * 0.5),
        gal,
        pal.text_secondary,
    );
    resp
}

fn cta_button(ui: &mut Ui, pal: &Palette, label: &str, icon: Icon, keys: &[&str]) -> Response {
    let h = 46.0_f32;
    let font = semibold(14.0);
    let gal = ui
        .painter()
        .layout_no_wrap(label.to_string(), font.clone(), pal.inverse_text);
    let key_font = semibold(10.5);
    let key_gals: Vec<_> = keys
        .iter()
        .map(|k| ui.painter().layout_no_wrap(k.to_string(), key_font.clone(), pal.inverse_text))
        .collect();
    let key_ws: Vec<f32> = key_gals.iter().map(|g| g.size().x + 14.0).collect();
    let keys_w: f32 = key_ws.iter().sum::<f32>() + 4.0 * (keys.len().saturating_sub(1)) as f32;
    let w = 18.0 + 17.0 + 9.0 + gal.size().x + 18.0 + keys_w + 14.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let fill = if pressed {
        pal.inverse_bg_active
    } else if hovered {
        pal.inverse_bg_hover
    } else {
        pal.inverse_bg
    };
    p.rect_filled(
        rect.translate(vec2(0.0, 3.0)).expand(1.0),
        CornerRadius::same(14),
        Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 90 } else { 26 }),
    );
    p.rect_filled(rect, CornerRadius::same(13), fill);
    let mut x = rect.left() + 18.0;
    let ic = Rect::from_center_size(pos2(x + 8.5, rect.center().y), vec2(17.0, 17.0));
    paint_icon(p, ic, icon, pal.inverse_text, fill);
    x += 17.0 + 9.0;
    let gal_w = gal.size().x;
    let gal_h = gal.size().y;
    p.galley(
        pos2(x, rect.center().y - gal_h * 0.5),
        gal,
        pal.inverse_text,
    );
    x += gal_w + 18.0;
    let keyfill = Color32::from_rgba_unmultiplied(
        pal.inverse_text.r(),
        pal.inverse_text.g(),
        pal.inverse_text.b(),
        if pal.is_dark { 28 } else { 24 },
    );
    for (g, kw) in key_gals.into_iter().zip(key_ws) {
        let kr = Rect::from_min_size(pos2(x, rect.center().y - 10.0), vec2(kw, 20.0));
        p.rect_filled(kr, CornerRadius::same(6), keyfill);
        p.galley(
            pos2(kr.center().x - g.size().x * 0.5, kr.center().y - g.size().y * 0.5),
            g,
            pal.inverse_text,
        );
        x += kw + 4.0;
    }
    resp
}

fn trust_item(ui: &mut Ui, pal: &Palette, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
        let (r, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        paint_icon(ui.painter(), r, Icon::Check, pal.text_secondary, pal.bg);
        ui.label(
            RichText::new(text)
                .font(regular(12.0))
                .color(pal.text_secondary),
        );
    });
}

fn feature_card(
    ui: &mut Ui,
    pal: &Palette,
    icon: Icon,
    index: &str,
    title: &str,
    body: &str,
    w: f32,
) {
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 134.0), Sense::hover());
    let p = ui.painter();
    let hovered = resp.hovered();
    let fill = if hovered { pal.panel_soft } else { pal.panel };
    let stroke = if hovered { pal.border_strong } else { pal.border };
    p.rect_filled(rect, CornerRadius::same(16), fill);
    p.rect_stroke(
        rect,
        CornerRadius::same(16),
        Stroke::new(1.0_f32, stroke),
        StrokeKind::Inside,
    );
    let tile = Rect::from_min_size(pos2(rect.left() + 16.0, rect.top() + 15.0), vec2(34.0, 34.0));
    let tile_fill = if hovered { pal.inverse_bg } else { pal.panel_soft };
    p.rect_filled(tile, CornerRadius::same(10), tile_fill);
    p.rect_stroke(
        tile,
        CornerRadius::same(10),
        Stroke::new(1.0_f32, if hovered { pal.inverse_bg } else { pal.border }),
        StrokeKind::Inside,
    );
    paint_icon(
        p,
        Rect::from_center_size(tile.center(), vec2(18.0, 18.0)),
        icon,
        if hovered { pal.inverse_text } else { pal.text },
        tile_fill,
    );
    p.text(
        pos2(rect.right() - 16.0, rect.top() + 18.0),
        Align2::RIGHT_TOP,
        index,
        mono(10.0),
        pal.text_muted,
    );
    p.text(
        pos2(rect.left() + 16.0, rect.top() + 60.0),
        Align2::LEFT_TOP,
        title,
        semibold(14.5),
        pal.text,
    );
    let gal = p.layout(body.to_string(), regular(12.0), pal.text_secondary, w - 32.0);
    p.galley(
        pos2(rect.left() + 16.0, rect.top() + 80.0),
        gal,
        pal.text_secondary,
    );
}

/// Hand-drawn return arrow (⏎) used in palette keycaps so it never depends on
/// font coverage for the U+21B5 glyph.
fn paint_enter_glyph(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = size;
    let x0 = center.x - s * 0.44;
    let x1 = center.x + s * 0.40;
    let top = center.y - s * 0.38;
    let mid = center.y + s * 0.16;
    let stroke = Stroke::new((s * 0.13).clamp(1.15, 2.0), color);
    p.add(Shape::line(
        vec![pos2(x1, top), pos2(x1, mid), pos2(x0 + s * 0.20, mid)],
        stroke,
    ));
    p.add(Shape::line(
        vec![
            pos2(x0 + s * 0.36, mid - s * 0.28),
            pos2(x0, mid),
            pos2(x0 + s * 0.36, mid + s * 0.28),
        ],
        stroke,
    ));
}

/// Hand-drawn stacked up/down chevrons for equal-sized palette keycaps.
fn paint_updown_glyph(p: &egui::Painter, center: Pos2, size: f32, color: Color32) {
    let s = size;
    let stroke = Stroke::new((s * 0.12).clamp(1.15, 2.0), color);
    for dir in [-1.0_f32, 1.0] {
        let cy = center.y + dir * s * 0.27;
        let tip_y = cy + dir * s * 0.20;
        let base_y = cy - dir * s * 0.20;
        let hw = s * 0.30;
        p.add(Shape::line(
            vec![
                pos2(center.x - hw, base_y),
                pos2(center.x, tip_y),
                pos2(center.x + hw, base_y),
            ],
            stroke,
        ));
    }
}

fn paint_cover(painter: &egui::Painter, tex: &TextureHandle, rect: Rect, img_w: u32, img_h: u32) {
    if img_w == 0 || img_h == 0 || rect.width() < 2.0 || rect.height() < 2.0 {
        return;
    }
    let ia = img_w as f32 / img_h as f32;
    let ra = rect.width() / rect.height();
    let (u0, v0, u1, v1) = if ia > ra {
        let frac = ra / ia;
        let u = (1.0 - frac) * 0.5;
        (u, 0.0, 1.0 - u, 1.0)
    } else {
        let frac = ia / ra;
        let v = (1.0 - frac) * 0.5;
        (0.0, v, 1.0, 1.0 - v)
    };
    painter.image(
        tex.id(),
        rect,
        Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)),
        Color32::WHITE,
    );
}

fn paint_hero_art(painter: &egui::Painter, rect: Rect, pal: &Palette) {
    if rect.width() < 180.0 || rect.height() < 140.0 {
        return;
    }
    let glow_col = if pal.is_dark {
        Color32::from_rgba_unmultiplied(245, 245, 247, 22)
    } else {
        Color32::from_rgba_unmultiplied(12, 12, 14, 20)
    };
    theme::soft_glow(painter, rect.center(), rect.width() * 0.5, glow_col, 18);

    let cw = 360.0_f32.min(rect.width() - 104.0).max(210.0);
    let s = cw / 360.0;
    let ch = 236.0 * s;
    let cx = rect.center().x + 6.0 * s;
    let cy = rect.center().y + 12.0 * s;
    let paper = Rect::from_center_size(pos2(cx, cy), vec2(cw, ch));
    let q = |x: f32, y: f32, w: f32, h: f32| -> Rect {
        Rect::from_min_size(pos2(paper.left() + x * s, paper.top() + y * s), vec2(w * s, h * s))
    };
    let rad = |r: f32| -> CornerRadius { CornerRadius::same((r * s).round().clamp(1.0, 255.0) as u8) };

    // ---- Back card: a second, abstract screenshot -------------------------
    let back = Rect::from_min_size(
        paper.min + vec2(34.0 * s, -24.0 * s),
        vec2(cw * 0.86, ch * 0.86),
    );
    painter.rect_filled(back, CornerRadius::same(15), pal.panel_soft);
    painter.rect_stroke(
        back,
        CornerRadius::same(15),
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    let bb = |x: f32, y: f32, w: f32, h: f32| -> Rect {
        Rect::from_min_size(pos2(back.left() + x * s, back.top() + y * s), vec2(w * s, h * s))
    };
    painter.rect_filled(bb(18.0, 18.0, 46.0, 7.0), rad(3.5), pal.alpha(pal.text, 150));
    painter.rect_filled(bb(18.0, 34.0, 104.0, 5.0), rad(2.5), pal.alpha(pal.text, 34));
    painter.rect_filled(bb(18.0, 46.0, 78.0, 5.0), rad(2.5), pal.alpha(pal.text, 34));
    painter.rect_filled(bb(136.0, 18.0, 120.0, 86.0), rad(9.0), pal.alpha(pal.text, 16));
    painter.rect_filled(bb(148.0, 30.0, 62.0, 6.0), rad(3.0), pal.alpha(pal.text, 46));
    painter.rect_filled(bb(148.0, 43.0, 90.0, 5.0), rad(2.5), pal.alpha(pal.text, 28));
    painter.rect_filled(bb(148.0, 55.0, 74.0, 5.0), rad(2.5), pal.alpha(pal.text, 28));
    painter.rect_filled(bb(148.0, 78.0, 44.0, 14.0), rad(7.0), pal.alpha(pal.text, 60));
    painter.rect_filled(bb(18.0, 66.0, 96.0, 5.0), rad(2.5), pal.alpha(pal.text, 34));
    painter.rect_filled(bb(18.0, 78.0, 68.0, 5.0), rad(2.5), pal.alpha(pal.text, 24));

    // ---- Paper shadow ------------------------------------------------------
    let shadow_base = Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 110 } else { 46 });
    for (grow, dy, a) in [(2.0, 10.0, 0.55_f32), (8.0, 18.0, 0.32), (16.0, 28.0, 0.16)] {
        painter.rect_filled(
            paper.translate(vec2(0.0, dy * s)).expand(grow * s),
            CornerRadius::same(18),
            Color32::from_rgba_unmultiplied(0, 0, 0, (shadow_base.a() as f32 * a) as u8),
        );
    }

    // ---- Paper (the "screenshot") -----------------------------------------
    let ink = Color32::from_rgb(16, 16, 19);
    let ink2 = Color32::from_rgb(84, 84, 94);
    let paper_fill = Color32::from_rgb(250, 250, 251);
    let red = Color32::from_rgb(255, 69, 58);
    let white = Color32::WHITE;
    painter.rect_filled(paper, CornerRadius::same(14), paper_fill);
    painter.rect_stroke(
        paper,
        CornerRadius::same(14),
        Stroke::new(1.0_f32, Color32::from_rgb(224, 224, 230)),
        StrokeKind::Inside,
    );

    // Window chrome strip
    painter.hline(
        paper.left() + 10.0 * s..=paper.right() - 10.0 * s,
        paper.top() + 33.0 * s,
        Stroke::new(1.0_f32, Color32::from_rgb(236, 236, 241)),
    );
    let dot_cols = [
        Color32::from_rgb(32, 32, 37),
        Color32::from_rgb(160, 160, 170),
        Color32::from_rgb(212, 212, 219),
    ];
    for (i, c) in dot_cols.iter().enumerate() {
        painter.circle_filled(
            pos2(paper.left() + (20.0 + i as f32 * 12.0) * s, paper.top() + 17.0 * s),
            3.1 * s,
            *c,
        );
    }
    painter.text(
        pos2(paper.left() + 62.0 * s, paper.top() + 17.0 * s),
        Align2::LEFT_CENTER,
        "Q4-report.pdf",
        semibold((10.5 * s).max(6.0)),
        ink2,
    );
    let page_chip = q(294.0, 10.0, 44.0, 14.0);
    painter.rect_filled(page_chip, rad(7.0), Color32::from_rgb(240, 240, 244));
    painter.text(
        page_chip.center(),
        Align2::CENTER_CENTER,
        "2 / 5",
        mono((8.5 * s).max(6.0)),
        ink2,
    );

    // Document heading
    painter.rect_filled(q(24.0, 49.0, 166.0, 11.0), rad(3.5), ink);
    painter.rect_filled(q(24.0, 67.0, 222.0, 6.0), rad(3.0), Color32::from_rgb(216, 216, 223));
    painter.hline(
        paper.left() + 24.0 * s..=paper.right() - 24.0 * s,
        paper.top() + 85.0 * s,
        Stroke::new(1.0_f32, Color32::from_rgb(238, 238, 243)),
    );

    // Table rows (one highlighted with a marker swipe)
    let rows = [(97.0_f32, 124.0_f32, 36.0_f32), (116.5, 98.0, 28.0), (136.0, 142.0, 44.0), (155.5, 82.0, 30.0)];
    // Marker swipe behind the second row.
    painter.rect_filled(
        q(32.0, 110.5, 164.0, 17.0),
        rad(5.0),
        Color32::from_rgba_unmultiplied(16, 16, 19, 30),
    );
    for (y, tw, aw) in rows {
        painter.rect_filled(q(24.0, y + 0.9, 5.0, 5.0), rad(1.5), Color32::from_rgb(190, 190, 200));
        painter.rect_filled(q(36.0, y, tw, 6.5), rad(3.2), Color32::from_rgb(203, 203, 212));
        painter.rect_filled(q(344.0 - aw, y, aw, 6.5), rad(3.2), Color32::from_rgb(166, 166, 178));
    }

    // Total row + red annotation rectangle
    painter.rect_filled(q(24.0, 185.0, 74.0, 6.5), rad(3.2), Color32::from_rgb(190, 190, 200));
    painter.rect_filled(q(280.0, 184.0, 64.0, 9.0), rad(3.5), ink);
    let red_rect = q(222.0, 176.0, 130.0, 25.0);
    painter.rect_stroke(
        red_rect,
        rad(8.0),
        Stroke::new((2.1 * s).max(1.4), red),
        StrokeKind::Inside,
    );

    // Step badges
    let badge = |cx: f32, cy: f32, n: &str| {
        let c = pos2(paper.left() + cx * s, paper.top() + cy * s);
        painter.circle_filled(c, 11.5 * s, paper_fill);
        painter.circle_filled(c, 9.6 * s, ink);
        painter.text(c, Align2::CENTER_CENTER, n, semibold((10.0 * s).max(6.0)), white);
    };
    badge(212.0, 54.5, "1");
    badge(352.0, 176.0, "2");

    // Red arrow along the right gutter, pointing down at the red rectangle.
    let a0 = pos2(paper.left() + 356.0 * s, paper.top() + 96.0 * s);
    let a1 = pos2(paper.left() + 356.0 * s, paper.top() + 165.0 * s);
    painter.line_segment([a0, a1 - vec2(0.0, 7.0 * s)], Stroke::new((2.2 * s).max(1.4), red));
    painter.add(egui::Shape::convex_polygon(
        vec![
            a1,
            a1 + vec2(-5.5 * s, -10.0 * s),
            a1 + vec2(5.5 * s, -10.0 * s),
        ],
        red,
        Stroke::NONE,
    ));

    // ---- Floating chips -----------------------------------------------------
    let chip_shadow = Color32::from_rgba_unmultiplied(0, 0, 0, if pal.is_dark { 120 } else { 42 });
    // Top-right: OCR result.
    let ocr_label = "Text recognized · 42 ms";
    let og = painter.layout_no_wrap(ocr_label.to_string(), semibold(11.0), pal.inverse_text);
    let chip_a_w = 16.0 + 14.0 + 7.0 + og.size().x + 16.0;
    let chip_a = Rect::from_min_size(
        pos2(
            (paper.right() - chip_a_w + 34.0).min(rect.right() - chip_a_w - 2.0),
            paper.top() - 17.0,
        ),
        vec2(chip_a_w, 30.0),
    );
    painter.rect_filled(
        chip_a.translate(vec2(0.0, 6.0)).expand(1.0),
        CornerRadius::same(12),
        Color32::from_rgba_unmultiplied(0, 0, 0, (chip_shadow.a() as f32 * 0.5) as u8),
    );
    painter.rect_filled(chip_a, CornerRadius::same(11), pal.inverse_bg);
    paint_icon(
        painter,
        Rect::from_center_size(pos2(chip_a.left() + 23.0, chip_a.center().y), vec2(14.0, 14.0)),
        Icon::Ocr,
        pal.inverse_text,
        pal.inverse_bg,
    );
    painter.galley(
        pos2(chip_a.left() + 37.0, chip_a.center().y - og.size().y * 0.5),
        og,
        pal.inverse_text,
    );

    // Bottom-left: copied confirmation.
    let copy_label = "Copied to clipboard";
    let cg = painter.layout_no_wrap(copy_label.to_string(), semibold(11.5), pal.text);
    let chip_b_w = 14.0 + 18.0 + 8.0 + cg.size().x + 16.0;
    let chip_b = Rect::from_min_size(
        pos2(
            (paper.left() - 28.0).max(rect.left() + 2.0),
            paper.bottom() - 21.0,
        ),
        vec2(chip_b_w, 36.0),
    );
    painter.rect_filled(
        chip_b.translate(vec2(0.0, 7.0)).expand(1.0),
        CornerRadius::same(14),
        Color32::from_rgba_unmultiplied(0, 0, 0, (chip_shadow.a() as f32 * 0.6) as u8),
    );
    painter.rect_filled(chip_b, CornerRadius::same(12), pal.panel);
    painter.rect_stroke(
        chip_b,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, pal.border_strong),
        StrokeKind::Inside,
    );
    let c_ic = Rect::from_center_size(pos2(chip_b.left() + 25.0, chip_b.center().y), vec2(20.0, 20.0));
    painter.circle_filled(c_ic.center(), 10.0, pal.inverse_bg);
    paint_icon(
        painter,
        Rect::from_center_size(c_ic.center(), vec2(11.0, 11.0)),
        Icon::Check,
        pal.inverse_text,
        pal.inverse_bg,
    );
    painter.galley(
        pos2(chip_b.left() + 42.0, chip_b.center().y - cg.size().y * 0.5),
        cg,
        pal.text,
    );
}

impl LastSnapApp {
    fn show_home(&mut self, ui: &mut Ui, ctx: &Context) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width();
                let pad_x = 44.0_f32;
                let max_w = 1180.0_f32;
                let content_w = (full_w - pad_x * 2.0).max(560.0).min(max_w);
                let left_pad = ((full_w - content_w) * 0.5).max(pad_x);
                ui.horizontal(|ui| {
                    ui.add_space(left_pad);
                    ui.vertical(|ui| {
                        ui.set_width(content_w);
                        ui.add_space(18.0);
                        self.home_hero(ui, ctx, content_w);
                        ui.add_space(18.0);
                        self.home_features(ui, content_w);
                        ui.add_space(14.0);
                        self.home_bottom(ui, ctx, content_w);
                        ui.add_space(10.0);
                        self.home_footer(ui, ctx, content_w);
                        ui.add_space(12.0);
                    });
                });
            });
    }

    fn home_hero(&mut self, ui: &mut Ui, ctx: &Context, width: f32) {
        let pal = self.pal;
        let hero_h = 302.0_f32;
        let left_w = if width >= 1020.0 {
            560.0
        } else {
            (width * 0.54).max(360.0)
        };
        let mut do_capture = false;
        let mut do_clipboard = false;

        ui.allocate_ui_with_layout(
            vec2(width, hero_h),
            Layout::left_to_right(Align::TOP),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.allocate_ui_with_layout(
                    vec2(left_w, hero_h),
                    Layout::top_down(Align::LEFT),
                    |ui| {
                        ui.set_width(left_w);
                        ui.add_space(4.0);
                        eyebrow_pill(ui, &pal, "NATIVE RUST  ·  WINDOWS 10 & 11");
                        ui.add_space(14.0);
                        let (hrect, _) = ui.allocate_exact_size(vec2(left_w, 104.0), Sense::hover());
                        let p = ui.painter();
                        p.text(
                            pos2(hrect.left(), hrect.top() - 4.0),
                            Align2::LEFT_TOP,
                            "The last screenshot",
                            semibold(44.0),
                            pal.text,
                        );
                        let g1 = p.layout_no_wrap("app you'll ".to_string(), semibold(44.0), pal.text);
                        let w1 = g1.size().x;
                        let g2 = p.layout_no_wrap("ever need.".to_string(), semibold(44.0), pal.text_muted);
                        let l2y = hrect.top() + 46.0;
                        p.galley(pos2(hrect.left(), l2y), g1, pal.text);
                        p.galley(pos2(hrect.left() + w1, l2y), g2, pal.text_muted);
                        ui.add_space(8.0);
                        ui.allocate_ui_with_layout(
                            vec2(436.0_f32.min(left_w), 44.0),
                            Layout::top_down(Align::LEFT),
                            |ui| {
                                ui.set_width(436.0_f32.min(left_w));
                                ui.label(
                                    RichText::new("Capture a region, mark it up, and pull the text straight out of it — in a blink. Runs entirely on your PC.")
                                        .font(regular(14.0))
                                        .color(pal.text_secondary),
                                );
                            },
                        );
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
                            if cta_button(ui, &pal, "Capture region", Icon::Capture, &["Ctrl", "Shift", "S"])
                                .clicked()
                            {
                                do_capture = true;
                            }
                            if button(
                                ui,
                                &pal,
                                "Clipboard history",
                                Some(Icon::Clipboard),
                                ButtonKind::Secondary,
                                0.0,
                                46.0,
                            )
                            .clicked()
                            {
                                do_clipboard = true;
                            }
                        });
                        ui.add_space(16.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = vec2(16.0, 0.0);
                            trust_item(ui, &pal, "100% on-device");
                            trust_item(ui, &pal, "No account");
                            trust_item(ui, &pal, "No cloud");
                        });
                    },
                );
                let avail = ui.available_rect_before_wrap();
                let art_w = (width - left_w).max(120.0).min(avail.width().max(120.0));
                let (art_rect, _) = ui.allocate_exact_size(vec2(art_w, hero_h), Sense::hover());
                paint_hero_art(ui.painter(), art_rect, &pal);
            },
        );

        if do_capture {
            self.start_capture(ctx);
        }
        if do_clipboard {
            if self.view == View::Editor {
                self.editor = None;
            }
            self.view = View::Clipboard;
            self.clip_ui.focus_requested = true;
            ctx.request_repaint();
        }
    }

    fn home_features(&mut self, ui: &mut Ui, width: f32) {
        let pal = self.pal;
        let gap = 14.0_f32;
        let card_w = ((width - gap * 3.0) / 4.0).floor();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);
            feature_card(
                ui,
                &pal,
                Icon::Capture,
                "01",
                "Instant capture",
                "Every monitor freezes in one frame. Drag, release, done.",
                card_w,
            );
            feature_card(
                ui,
                &pal,
                Icon::Pen,
                "02",
                "Mark it up",
                "Arrows, shapes, blur, steps and shaped Arabic + English text.",
                card_w,
            );
            feature_card(
                ui,
                &pal,
                Icon::Ocr,
                "03",
                "Copy the words",
                "Windows OCR reads every installed language, right on your PC.",
                card_w,
            );
            feature_card(
                ui,
                &pal,
                Icon::Clipboard,
                "04",
                "Clipboard memory",
                "Search, pin and paste anything you copied. Optional Ctrl+V.",
                card_w,
            );
        });
    }

    fn home_bottom(&mut self, ui: &mut Ui, ctx: &Context, width: f32) {
        let pal = self.pal;
        let gap = 14.0_f32;
        let right_w = 318.0_f32.min((width * 0.32).max(280.0));
        let left_w = width - right_w - gap;
        let mut clicked_path: Option<PathBuf> = None;
        let mut open_folder = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, 0.0);

            // ---- Recent captures -------------------------------------------
            ui.allocate_ui_with_layout(
                vec2(left_w, 174.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    theme::card_frame(&pal, 16, 14).show(ui, |ui| {
                        ui.set_width(left_w - 28.0);
                        ui.horizontal(|ui| {
                            section_label(ui, &pal, "Recent captures");
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if !self.recent.is_empty()
                                    && text_button(ui, &pal, "Open folder", Some(Icon::Folder), pal.text_secondary)
                                        .on_hover_text("Open the folder where LastSnap saves images")
                                        .clicked()
                                {
                                    open_folder = true;
                                }
                            });
                        });
                        ui.add_space(6.0);

                        if self.recent.is_empty() {
                            let (r, _) = ui.allocate_exact_size(
                                vec2(ui.available_width(), 102.0),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            p.rect_filled(r, CornerRadius::same(12), pal.panel_soft);
                            let dash_col = pal.border_strong;
                            let draw_dash = |a: Pos2, b: Pos2| {
                                let d = b - a;
                                let len = d.length();
                                if len < 1.0 {
                                    return;
                                }
                                let dir = d / len;
                                let mut t = 0.0;
                                while t < len {
                                    let e = (t + 6.0).min(len);
                                    p.line_segment([a + dir * t, a + dir * e], Stroke::new(1.0_f32, dash_col));
                                    t += 11.0;
                                }
                            };
                            draw_dash(r.left_top() + vec2(1.0, 1.0), r.right_top() + vec2(-1.0, 1.0));
                            draw_dash(r.right_top() + vec2(-1.0, 1.0), r.right_bottom() + vec2(-1.0, -1.0));
                            draw_dash(r.right_bottom() + vec2(-1.0, -1.0), r.left_bottom() + vec2(1.0, -1.0));
                            draw_dash(r.left_bottom() + vec2(1.0, -1.0), r.left_top() + vec2(1.0, 1.0));
                            let icon_c = pos2(r.left() + 42.0, r.center().y);
                            p.circle_filled(icon_c, 18.0, pal.panel);
                            p.circle_stroke(icon_c, 18.0, Stroke::new(1.0_f32, pal.border));
                            paint_icon(
                                p,
                                Rect::from_center_size(icon_c, vec2(16.0, 16.0)),
                                Icon::Image,
                                pal.text_secondary,
                                pal.panel,
                            );
                            p.text(
                                pos2(r.left() + 72.0, r.center().y - 17.0),
                                Align2::LEFT_TOP,
                                "Nothing captured yet",
                                semibold(13.5),
                                pal.text,
                            );
                            p.text(
                                pos2(r.left() + 72.0, r.center().y + 2.0),
                                Align2::LEFT_TOP,
                                "Press Ctrl+Shift+S anywhere and drag a region.",
                                regular(12.0),
                                pal.text_secondary,
                            );
                        } else {
                            let count = 4usize.min(self.recent.len());
                            let gap2 = 10.0_f32;
                            let avail = ui.available_width();
                            let cell_w = ((avail - gap2 * (count as f32 - 1.0)) / count as f32).floor();
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing = vec2(gap2, 0.0);
                                for shot in self.recent.iter().take(count) {
                                    let (rect, resp) = ui.allocate_exact_size(
                                        vec2(cell_w, 102.0),
                                        Sense::click(),
                                    );
                                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                    let p = ui.painter();
                                    let img_rect = Rect::from_min_size(
                                        rect.min,
                                        vec2(cell_w, 74.0),
                                    );
                                    let hovered = resp.hovered();
                                    p.rect_filled(
                                        img_rect,
                                        CornerRadius::same(11),
                                        pal.panel_soft,
                                    );
                                    paint_cover(
                                        p,
                                        &shot.tex,
                                        img_rect.shrink(3.0),
                                        shot.width,
                                        shot.height,
                                    );
                                    p.rect_stroke(
                                        img_rect,
                                        CornerRadius::same(11),
                                        Stroke::new(
                                            1.0_f32,
                                            if hovered { pal.text_secondary } else { pal.border },
                                        ),
                                        StrokeKind::Inside,
                                    );
                                    if hovered {
                                        let tag = Rect::from_min_size(
                                            pos2(img_rect.right() - 56.0, img_rect.top() + 6.0),
                                            vec2(50.0, 20.0),
                                        );
                                        p.rect_filled(tag, CornerRadius::same(6), pal.inverse_bg);
                                        p.text(
                                            tag.center(),
                                            Align2::CENTER_CENTER,
                                            "Open",
                                            semibold(10.0),
                                            pal.inverse_text,
                                        );
                                    }
                                    let name = crate::widgets::truncate_chars(&shot.name, 20);
                                    p.text(
                                        pos2(rect.left() + 2.0, img_rect.bottom() + 7.0),
                                        Align2::LEFT_TOP,
                                        name,
                                        semibold(11.5),
                                        pal.text,
                                    );
                                    p.text(
                                        pos2(rect.left() + 2.0, img_rect.bottom() + 22.0),
                                        Align2::LEFT_TOP,
                                        format!("{} × {}", shot.width, shot.height),
                                        mono(10.0),
                                        pal.text_muted,
                                    );
                                    if resp.clicked() {
                                        clicked_path = Some(shot.path.clone());
                                    }
                                }
                            });
                        }
                    });
                },
            );

            // ---- Shortcuts ---------------------------------------------------
            ui.allocate_ui_with_layout(
                vec2(right_w, 174.0),
                Layout::top_down(Align::LEFT),
                |ui| {
                    theme::card_frame(&pal, 16, 14).show(ui, |ui| {
                        ui.set_width(right_w - 28.0);
                        section_label(ui, &pal, "Shortcuts");
                        ui.add_space(8.0);
                        shortcut_row(ui, &pal, "Capture region", Some(&["Ctrl", "Shift", "S"]), None);
                        shortcut_row(ui, &pal, "Clipboard palette", Some(&["Ctrl", "Shift", "V"]), None);
                        shortcut_row(
                            ui,
                            &pal,
                            "Ctrl+V palette",
                            None,
                            Some(if self.config.replace_ctrl_v { "On" } else { "Optional" }),
                        );
                        shortcut_row(
                            ui,
                            &pal,
                            "Print Screen",
                            None,
                            Some(if self.config.printscreen_capture { "On" } else { "Off" }),
                        );
                    });
                },
            );
        });

        if open_folder {
            let dir = self.config.save_dir_path();
            let _ = std::fs::create_dir_all(&dir);
            let _ = open::that(&dir);
        }
        if let Some(path) = clicked_path {
            self.open_path(ctx, &path);
        }
    }

    fn home_footer(&mut self, ui: &mut Ui, _ctx: &Context, width: f32) {
        let pal = self.pal;
        ui.allocate_ui_with_layout(
            vec2(width, 26.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                ui.set_width(width);
                ui.label(
                    RichText::new(format!(
                        "LastSnap v{}  ·  Built with Rust  ·  Everything stays on your PC",
                        crate::APP_VERSION
                    ))
                    .font(regular(11.5))
                    .color(pal.text_muted),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                    if text_button(ui, &pal, "GitHub", Some(Icon::External), pal.text_secondary)
                        .on_hover_text(crate::GITHUB)
                        .clicked()
                    {
                        platform::open_uri(crate::GITHUB);
                    }
                    if text_button(ui, &pal, "Website", Some(Icon::External), pal.text_secondary)
                        .on_hover_text(crate::WEBSITE)
                        .clicked()
                    {
                        platform::open_uri(crate::WEBSITE);
                    }
                });
            },
        );
    }
}

fn shortcut_row(
    ui: &mut Ui,
    pal: &Palette,
    label: &str,
    keys: Option<&[&str]>,
    badge_text: Option<&str>,
) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
    let p = ui.painter();
    let gal = p.layout_no_wrap(label.to_string(), regular(12.5), pal.text_secondary);
    p.galley(
        pos2(rect.left(), rect.center().y - gal.size().y * 0.5),
        gal,
        pal.text_secondary,
    );
    if let Some(keys) = keys {
        // Lay keycaps from the right edge.
        let mut total = 0.0_f32;
        let mut widths = Vec::new();
        for k in keys {
            let g = p.layout_no_wrap(k.to_string(), semibold(11.0), pal.text_secondary);
            let w = g.size().x + 14.0;
            widths.push((g, w));
            total += w + 4.0;
        }
        total -= 4.0;
        let mut x = rect.right() - total;
        for (g, w) in widths {
            let kr = Rect::from_min_size(pos2(x, rect.center().y - 10.0), vec2(w, 20.0));
            p.rect_filled(kr, CornerRadius::same(6), pal.panel_soft);
            p.rect_stroke(
                kr,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, pal.border),
                StrokeKind::Inside,
            );
            p.galley(
                pos2(kr.center().x - g.size().x * 0.5, kr.center().y - g.size().y * 0.5),
                g,
                pal.text_secondary,
            );
            x += w + 4.0;
        }
    } else if let Some(text) = badge_text {
        let g = p.layout_no_wrap(text.to_string(), semibold(10.5), pal.text_secondary);
        let w = g.size().x + 16.0;
        let br = Rect::from_min_size(
            pos2(rect.right() - w, rect.center().y - 10.5),
            vec2(w, 21.0),
        );
        let on = text == "On";
        p.rect_filled(
            br,
            CornerRadius::same(10),
            if on { pal.inverse_bg } else { pal.panel_soft },
        );
        if !on {
            p.rect_stroke(
                br,
                CornerRadius::same(10),
                Stroke::new(1.0_f32, pal.border),
                StrokeKind::Inside,
            );
        }
        let col = if on { pal.inverse_text } else { pal.text_muted };
        p.galley(
            pos2(br.center().x - g.size().x * 0.5, br.center().y - g.size().y * 0.5),
            g,
            col,
        );
    }
}

// ---------------------------------------------------------------------------
// Clipboard view
// ---------------------------------------------------------------------------

fn fmt_count(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn filter_chip(ui: &mut Ui, pal: &Palette, label: &str, count: usize, active: bool) -> bool {
    let gal = ui
        .painter()
        .layout_no_wrap(label.to_string(), semibold(12.0), pal.text);
    let cg = ui
        .painter()
        .layout_no_wrap(count.to_string(), mono(10.5), pal.text_muted);
    let w = 12.0 + gal.size().x + 6.0 + cg.size().x + 12.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 30.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    if active {
        p.rect_filled(rect, CornerRadius::same(9), pal.inverse_bg);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(9), pal.hover);
    } else {
        p.rect_filled(rect, CornerRadius::same(9), pal.panel_soft);
        p.rect_stroke(
            rect,
            CornerRadius::same(9),
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
    }
    let fg = if active { pal.inverse_text } else { pal.text };
    let ccol = if active {
        pal.alpha(pal.inverse_text, 150)
    } else {
        pal.text_muted
    };
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - gal.size().y * 0.5),
        gal,
        fg,
    );
    p.galley(
        pos2(rect.right() - 12.0 - cg.size().x, rect.center().y - cg.size().y * 0.5),
        cg,
        ccol,
    );
    resp.clicked()
}

fn paint_row_action(
    ui: &mut Ui,
    pal: &Palette,
    rect: Rect,
    id: Id,
    icon: Icon,
    active: bool,
    tooltip: &str,
    base_bg: Color32,
) -> bool {
    let resp = ui
        .interact(rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    let (fill, fg, bg) = if active {
        (pal.inverse_bg, pal.inverse_text, pal.inverse_bg)
    } else if resp.hovered() {
        (pal.active, pal.text, pal.active)
    } else {
        (Color32::TRANSPARENT, pal.text_muted, base_bg)
    };
    if fill != Color32::TRANSPARENT {
        p.rect_filled(rect, CornerRadius::same(9), fill);
    }
    paint_icon(
        p,
        Rect::from_center_size(rect.center(), vec2(15.0, 15.0)),
        icon,
        fg,
        bg,
    );
    let clicked = resp.clicked();
    if resp.hovered() {
        let _ = resp.on_hover_text(tooltip);
    }
    clicked
}

impl LastSnapApp {
    fn paste_external(&mut self, _ctx: &Context, id: u64) {
        let ok = {
            let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
            let ok = g.paste_item(id);
            if ok {
                g.touch();
            }
            ok
        };
        if !ok {
            self.set_toast("Could not copy this item", true);
            return;
        }
        let target = platform::last_external_hwnd();
        platform::paste_into_window(target);
    }

    fn show_clipboard(&mut self, ui: &mut Ui, ctx: &Context) {
        let pal = self.pal;
        self.refresh_clip_rows(ctx);
        if ctx.input(|i| (i.modifiers.ctrl || i.modifiers.command) && i.key_pressed(Key::F)) {
            self.clip_ui.focus_requested = true;
        }

        let full = ui.available_rect_before_wrap();
        let pad_x = 44.0_f32.max((full.width() - 1040.0) * 0.5);
        let inner_w = (full.width() - pad_x * 2.0).max(320.0);

        let mut copy_id: Option<u64> = None;
        let mut paste_id: Option<u64> = None;
        let mut pin_id: Option<u64> = None;
        let mut delete_id: Option<u64> = None;
        let mut clear_all = false;
        let mut do_capture = false;

        let page_rect = Rect::from_min_max(
            pos2(full.left() + pad_x, full.top()),
            pos2(full.left() + pad_x + inner_w, full.bottom()),
        );

        ui.scope_builder(
            UiBuilder::new()
                .id_salt("clip-page")
                .max_rect(page_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(page_rect);
                ui.set_width(inner_w);
                ui.add_space(24.0);

                // ---- Header ---------------------------------------------------
                ui.allocate_ui_with_layout(
                    vec2(inner_w, 58.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.label(RichText::new("Clipboard").font(semibold(27.0)).color(pal.text));
                            ui.label(
                                RichText::new("Everything you copy lands here — searchable, pinnable, and kept only in memory.")
                                    .font(regular(13.0))
                                    .color(pal.text_secondary),
                            );
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.x = 8.0;
                            if button(
                                ui,
                                &pal,
                                "Clear history",
                                Some(Icon::Trash),
                                ButtonKind::Secondary,
                                0.0,
                                36.0,
                            )
                            .on_hover_text("Remove all items except pinned ones")
                            .clicked()
                            {
                                clear_all = true;
                            }
                            badge(
                                ui,
                                &pal,
                                &format!("{} items", self.clip_ui.rows.len()),
                                Some(Icon::Clipboard),
                                false,
                            );
                            if button(
                                ui,
                                &pal,
                                "Capture",
                                Some(Icon::Capture),
                                ButtonKind::Ghost,
                                0.0,
                                36.0,
                            )
                            .on_hover_text("Take a new region capture (Ctrl+Shift+S)")
                            .clicked()
                            {
                                do_capture = true;
                            }
                        });
                    },
                );

                // ---- Search ---------------------------------------------------
                ui.add_space(16.0);
                let bar_w = inner_w;
                let (bar_rect, _) = ui.allocate_exact_size(vec2(bar_w, 46.0), Sense::hover());
                let mut opts = ShapedInputOpts::new(Id::new("clip-search"), &pal, bar_w);
                opts.min_height = 46.0;
                opts.max_height = 46.0;
                opts.font_size = 15.0;
                opts.padding = vec2(42.0, 12.0);
                opts.radius = 13;
                opts.fill = pal.panel;
                opts.placeholder = "Search your clipboard…";
                opts.border_focus = pal.border_strong;
                opts.request_focus = self.clip_ui.focus_requested;
                self.clip_ui.focus_requested = false;
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("clip-search-scope")
                        .max_rect(bar_rect)
                        .layout(Layout::left_to_right(Align::Center)),
                    |ui| {
                        let _ = shaped_input(ui, &mut self.renderer, &mut self.clip_ui.search, opts);
                    },
                );
                paint_icon(
                    ui.painter(),
                    Rect::from_center_size(pos2(bar_rect.left() + 23.0, bar_rect.center().y), vec2(16.0, 16.0)),
                    Icon::Search,
                    pal.text_muted,
                    pal.panel,
                );

                // ---- Filters --------------------------------------------------
                let submitted = self.clip_ui.search.submitted;
                let cancelled = self.clip_ui.search.cancelled;
                if cancelled {
                    if !self.clip_ui.search.text.is_empty() {
                        self.clip_ui.search.clear();
                    }
                }

                ui.add_space(10.0);
                let n_all = self.clip_ui.rows.len();
                let n_text = self.clip_ui.rows.iter().filter(|r| !r.is_image).count();
                let n_img = self.clip_ui.rows.iter().filter(|r| r.is_image).count();
                let n_pin = self.clip_ui.rows.iter().filter(|r| r.pinned).count();
                let mut new_filter: Option<usize> = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);
                    for (i, (label, count)) in [
                        ("All", n_all),
                        ("Text", n_text),
                        ("Images", n_img),
                        ("Pinned", n_pin),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        if filter_chip(ui, &pal, label, count, self.clip_ui.filter == i) {
                            new_filter = Some(i);
                        }
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new("↑ ↓ move   ·   Enter paste   ·   click copies")
                                .font(regular(11.5))
                                .color(pal.text_muted),
                        );
                    });
                });
                if let Some(f) = new_filter {
                    self.clip_ui.filter = f;
                    self.clip_ui.selected = 0;
                }

                // ---- List -----------------------------------------------------
                let ls = egui::style::ScrollStyle::thin();
                let _ = ls;
                let indices = self.filtered_rows();
                let n = indices.len();
                let mut nav: i32 = 0;
                ctx.input(|i| {
                    if i.key_pressed(Key::ArrowDown) {
                        nav += 1;
                    }
                    if i.key_pressed(Key::ArrowUp) {
                        nav -= 1;
                    }
                    if i.key_pressed(Key::PageDown) {
                        nav += 5;
                    }
                    if i.key_pressed(Key::PageUp) {
                        nav -= 5;
                    }
                });
                let mut activate = false;
                if n > 0 {
                    let cur = self.clip_ui.selected.min(n - 1);
                    if nav != 0 {
                        self.clip_ui.selected =
                            (cur as i32 + nav).clamp(0, n as i32 - 1) as usize;
                        self.clip_ui.scroll_to_selected = true;
                    } else {
                        self.clip_ui.selected = cur;
                    }
                    if submitted {
                        activate = true;
                    }
                } else {
                    self.clip_ui.selected = 0;
                }

                let list_top = ui.cursor().top() + 12.0;
                let list_rect = Rect::from_min_max(
                    pos2(page_rect.left(), list_top),
                    pos2(page_rect.right(), full.bottom() - 6.0),
                );
                ui.scope_builder(
                    UiBuilder::new()
                        .id_salt("clip-list-scope")
                        .max_rect(list_rect)
                        .layout(Layout::top_down(Align::LEFT)),
                    |ui| {
                        ui.set_clip_rect(list_rect);
                        let selected = self.clip_ui.selected;
                        let scroll_flag = self.clip_ui.scroll_to_selected;
                        let rows = &self.clip_ui.rows;
                        let blocks = &mut self.clip_ui.blocks;
                        let thumbs = &self.clip_ui.thumbs;
                        let renderer = &mut self.renderer;
                        let mut scrolled = false;

                        if n == 0 {
                            // Empty state.
                            let (r, _) = ui.allocate_exact_size(
                                vec2(list_rect.width(), list_rect.height().min(320.0)),
                                Sense::hover(),
                            );
                            let p = ui.painter();
                            let c = pos2(r.center().x, r.center().y - 26.0);
                            p.circle_filled(c, 32.0, pal.panel_soft);
                            p.circle_stroke(c, 32.0, Stroke::new(1.0_f32, pal.border));
                            paint_icon(
                                p,
                                Rect::from_center_size(c, vec2(26.0, 26.0)),
                                if rows.is_empty() { Icon::Clipboard } else { Icon::Search },
                                pal.text_secondary,
                                pal.panel_soft,
                            );
                            let (title, sub) = if rows.is_empty() {
                                (
                                    "Your clipboard is empty",
                                    "Copy text or an image in any app and it will appear here right away.",
                                )
                            } else {
                                (
                                    "No matches",
                                    "Try a different word, or switch the filter above.",
                                )
                            };
                            p.text(
                                pos2(r.center().x, c.y + 52.0),
                                Align2::CENTER_TOP,
                                title,
                                semibold(16.0),
                                pal.text,
                            );
                            p.text(
                                pos2(r.center().x, c.y + 78.0),
                                Align2::CENTER_TOP,
                                sub,
                                regular(12.5),
                                pal.text_secondary,
                            );
                        } else {
                            ScrollArea::vertical()
                                .id_salt("clip-list")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let row_w = (list_rect.width() - 20.0).max(300.0);
                                    ui.set_width(row_w);
                                    for (pos, &ri) in indices.iter().enumerate() {
                                        let row = &rows[ri];
                                        let (rect, resp) = ui.allocate_exact_size(
                                            vec2(row_w, 80.0),
                                            Sense::click(),
                                        );
                                        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                        let is_sel = pos == selected;
                                        let hovered = resp.hovered();
                                        if is_sel && scroll_flag && !scrolled {
                                            ui.scroll_to_rect(rect, Some(Align::Center));
                                            scrolled = true;
                                        }
                                        let p = ui.painter();
                                        let fill = if is_sel || hovered {
                                            pal.panel_soft
                                        } else {
                                            pal.panel
                                        };
                                        let border = if is_sel {
                                            pal.border_strong
                                        } else if hovered {
                                            pal.border_strong
                                        } else {
                                            pal.border
                                        };
                                        p.rect_filled(rect, CornerRadius::same(14), fill);
                                        p.rect_stroke(
                                            rect,
                                            CornerRadius::same(14),
                                            Stroke::new(1.0_f32, border),
                                            StrokeKind::Inside,
                                        );
                                        if is_sel {
                                            let accent = Rect::from_min_size(
                                                pos2(rect.left() + 0.0, rect.center().y - 14.0),
                                                vec2(3.0, 28.0),
                                            );
                                            p.rect_filled(accent, CornerRadius::same(2), pal.inverse_bg);
                                        }

                                        // Leading type tile.
                                        let tile = Rect::from_center_size(
                                            pos2(rect.left() + 38.0, rect.center().y),
                                            vec2(40.0, 40.0),
                                        );
                                        let tile_fill = if is_sel || hovered {
                                            pal.panel
                                        } else {
                                            pal.panel_soft
                                        };
                                        p.rect_filled(tile, CornerRadius::same(11), tile_fill);
                                        p.rect_stroke(
                                            tile,
                                            CornerRadius::same(11),
                                            Stroke::new(1.0_f32, pal.border),
                                            StrokeKind::Inside,
                                        );
                                        paint_icon(
                                            p,
                                            Rect::from_center_size(tile.center(), vec2(18.0, 18.0)),
                                            if row.is_image { Icon::Image } else { Icon::Text },
                                            if is_sel { pal.text } else { pal.text_secondary },
                                            tile_fill,
                                        );

                                        let content_left = rect.left() + 68.0;
                                        let actions_w = 116.0_f32;
                                        let text_w = (rect.right() - actions_w - content_left - 8.0).max(80.0);

                                        if row.is_image {
                                            let thumb_rect = Rect::from_min_size(
                                                pos2(content_left, rect.top() + 9.0),
                                                vec2(102.0, 62.0),
                                            );
                                            p.rect_filled(thumb_rect, CornerRadius::same(10), pal.panel_soft);
                                            if let Some(tex) = thumbs.get(&(row.id, row.hash)) {
                                                paint_cover(
                                                    p,
                                                    tex,
                                                    thumb_rect.shrink(2.5),
                                                    row.thumb_dims.0.max(1),
                                                    row.thumb_dims.1.max(1),
                                                );
                                            } else {
                                                paint_icon(
                                                    p,
                                                    Rect::from_center_size(thumb_rect.center(), vec2(22.0, 22.0)),
                                                    Icon::Image,
                                                    pal.text_muted,
                                                    pal.panel_soft,
                                                );
                                            }
                                            p.rect_stroke(
                                                thumb_rect,
                                                CornerRadius::same(10),
                                                Stroke::new(1.0_f32, pal.border),
                                                StrokeKind::Inside,
                                            );
                                            let tx = content_left + 114.0;
                                            p.text(
                                                pos2(tx, rect.top() + 15.0),
                                                Align2::LEFT_TOP,
                                                "Image",
                                                semibold(13.5),
                                                pal.text,
                                            );
                                            p.text(
                                                pos2(tx, rect.top() + 36.0),
                                                Align2::LEFT_TOP,
                                                format!("{}  ·  {}", row.image_label, row.time_label),
                                                regular(12.0),
                                                pal.text_secondary,
                                            );
                                            p.text(
                                                pos2(tx, rect.top() + 54.0),
                                                Align2::LEFT_TOP,
                                                format!("{} pixels", fmt_count(row.chars)),
                                                mono(10.5),
                                                pal.text_muted,
                                            );
                                        } else {
                                            let max_chars =
                                                (((text_w / 6.9) * 2.0) as usize).clamp(48, 190);
                                            let preview = if row.preview.chars().count() > max_chars {
                                                let mut s: String =
                                                    row.preview.chars().take(max_chars).collect();
                                                s.push('…');
                                                s
                                            } else {
                                                row.preview.clone()
                                            };
                                            let block =
                                                blocks.entry(row.id).or_insert_with(ShapedBlock::new);
                                            if let Some((tex, size, _rtl)) = block.ensure(
                                                ctx,
                                                renderer,
                                                Id::new(("clip-block", row.id)),
                                                &preview,
                                                13.5,
                                                pal.text,
                                                text_w,
                                            ) {
                                                let pos = pos2(content_left, rect.top() + 12.0);
                                                let clip = Rect::from_min_max(
                                                    pos2(content_left - 2.0, rect.top() + 6.0),
                                                    pos2(content_left + text_w + 4.0, rect.top() + 55.0),
                                                );
                                                p.with_clip_rect(clip).image(
                                                    tex.id(),
                                                    Rect::from_min_size(pos, size),
                                                    Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                                    Color32::WHITE,
                                                );
                                            }
                                            p.text(
                                                pos2(content_left, rect.top() + 57.0),
                                                Align2::LEFT_TOP,
                                                format!("{}  ·  {} characters", row.time_label, fmt_count(row.chars)),
                                                regular(11.5),
                                                pal.text_muted,
                                            );
                                        }

                                        // Row actions.
                                        let center_y = rect.center().y - 15.0;
                                        let pin_rect = Rect::from_min_size(
                                            pos2(rect.right() - 112.0, center_y),
                                            vec2(30.0, 30.0),
                                        );
                                        let paste_rect = Rect::from_min_size(
                                            pos2(rect.right() - 76.0, center_y),
                                            vec2(30.0, 30.0),
                                        );
                                        let del_rect = Rect::from_min_size(
                                            pos2(rect.right() - 40.0, center_y),
                                            vec2(30.0, 30.0),
                                        );
                                        if paint_row_action(
                                            ui,
                                            &pal,
                                            pin_rect,
                                            Id::new(("clip-pin", row.id)),
                                            Icon::Pin,
                                            row.pinned,
                                            if row.pinned { "Unpin" } else { "Pin to top" },
                                            fill,
                                        ) {
                                            pin_id = Some(row.id);
                                        }
                                        if paint_row_action(
                                            ui,
                                            &pal,
                                            paste_rect,
                                            Id::new(("clip-paste", row.id)),
                                            Icon::ArrowRight,
                                            false,
                                            "Copy and paste into the previous window",
                                            fill,
                                        ) {
                                            paste_id = Some(row.id);
                                        }
                                        if paint_row_action(
                                            ui,
                                            &pal,
                                            del_rect,
                                            Id::new(("clip-delete", row.id)),
                                            Icon::Trash,
                                            false,
                                            "Remove from history",
                                            fill,
                                        ) {
                                            delete_id = Some(row.id);
                                        }

                                        if resp.double_clicked() {
                                            paste_id = Some(row.id);
                                        } else if resp.clicked() {
                                            copy_id = Some(row.id);
                                        }
                                        ui.add_space(8.0);
                                    }
                                    ui.add_space(4.0);
                                });
                        }
                        if scrolled {
                            // cleared below
                        }
                    },
                );
                if self.clip_ui.scroll_to_selected {
                    self.clip_ui.scroll_to_selected = false;
                }
                if activate {
                    if let Some(&ri) = indices.get(self.clip_ui.selected) {
                        if let Some(row) = self.clip_ui.rows.get(ri) {
                            paste_id = Some(row.id);
                        }
                    }
                }
            },
        );

        if clear_all {
            {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                g.clear();
            }
            self.refresh_clip_rows(ctx);
            self.clip_ui.selected = 0;
            self.set_toast("Cleared unpinned items", false);
        }
        if let Some(id) = pin_id {
            {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                g.toggle_pin(id);
            }
            self.refresh_clip_rows(ctx);
        }
        if let Some(id) = delete_id {
            {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                g.remove(id);
            }
            self.refresh_clip_rows(ctx);
            self.set_toast("Removed from history", false);
        }
        if let Some(id) = copy_id {
            let ok = {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                let ok = g.paste_item(id);
                g.touch();
                ok
            };
            if ok {
                self.refresh_clip_rows(ctx);
                self.set_toast("Copied to clipboard", false);
            } else {
                self.set_toast("Could not access the clipboard", true);
            }
        }
        if let Some(id) = paste_id {
            self.paste_external(ctx, id);
        }
        if do_capture {
            self.start_capture(ctx);
        }
    }
}

// ---------------------------------------------------------------------------
// Settings view
// ---------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
struct SettingsSnapshot {
    theme: ThemeMode,
    launch_at_startup: bool,
    printscreen_capture: bool,
    replace_ctrl_v: bool,
    history_limit: usize,
    image_history_limit: usize,
    ocr_language: Option<String>,
}

impl SettingsSnapshot {
    fn capture(c: &Config) -> Self {
        Self {
            theme: c.theme,
            launch_at_startup: c.launch_at_startup,
            printscreen_capture: c.printscreen_capture,
            replace_ctrl_v: c.replace_ctrl_v,
            history_limit: c.history_limit,
            image_history_limit: c.image_history_limit,
            ocr_language: c.ocr_language.clone(),
        }
    }
}

fn settings_row(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    desc: &str,
    control_w: f32,
    control: impl FnOnce(&mut Ui),
) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
    let text_w = (w - control_w - 18.0).max(90.0);
    {
        let p = ui.painter();
        let tg = p.layout(title.to_string(), semibold(13.5), pal.text, text_w);
        let dg = p.layout(desc.to_string(), regular(11.6), pal.text_secondary, text_w);
        p.galley(pos2(rect.left(), rect.top() + 9.0), tg, pal.text);
        p.galley(pos2(rect.left(), rect.top() + 30.0), dg, pal.text_secondary);
    }
    let ctl = Rect::from_min_max(
        pos2(rect.right() - control_w, rect.top() + 6.0),
        pos2(rect.right(), rect.bottom() - 6.0),
    );
    ui.scope_builder(
        UiBuilder::new()
            .id_salt(("set-ctl", title))
            .max_rect(ctl)
            .layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.set_clip_rect(ctl);
            control(ui);
        },
    );
    ui.painter().hline(
        rect.left()..=rect.right(),
        rect.bottom() - 0.5,
        Stroke::new(1.0_f32, pal.border),
    );
}

fn settings_card_header(ui: &mut Ui, pal: &Palette, icon: Icon, title: &str, sub: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 0.0);
        let (tile, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
        let p = ui.painter();
        p.rect_filled(tile, CornerRadius::same(10), pal.panel_soft);
        p.rect_stroke(
            tile,
            CornerRadius::same(10),
            Stroke::new(1.0_f32, pal.border),
            StrokeKind::Inside,
        );
        paint_icon(
            p,
            Rect::from_center_size(tile.center(), vec2(17.0, 17.0)),
            icon,
            pal.text,
            pal.panel_soft,
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).font(semibold(15.0)).color(pal.text));
            ui.label(RichText::new(sub).font(regular(11.5)).color(pal.text_muted));
        });
    });
}

fn language_radio_row(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    tag: &str,
    selected: bool,
) -> bool {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 42.0), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), pal.hover);
    }
    let radio_c = pos2(rect.left() + 14.0, rect.center().y);
    if selected {
        p.circle_filled(radio_c, 8.0, pal.inverse_bg);
        p.circle_filled(radio_c, 3.2, pal.inverse_text);
    } else {
        p.circle_stroke(radio_c, 7.5, Stroke::new(1.4_f32, pal.border_strong));
    }
    p.text(
        pos2(rect.left() + 32.0, rect.center().y),
        Align2::LEFT_CENTER,
        title,
        semibold(13.0),
        pal.text,
    );
    if !tag.is_empty() {
        p.text(
            pos2(rect.right() - 8.0, rect.center().y),
            Align2::RIGHT_CENTER,
            tag,
            mono(10.5),
            pal.text_muted,
        );
    }
    resp.clicked()
}

impl LastSnapApp {
    fn show_settings(&mut self, ui: &mut Ui, ctx: &Context) {
        let pal = self.pal;
        let before = SettingsSnapshot::capture(&self.config);
        let mut clear_history = false;
        let mut open_folder = false;
        let mut browse_dir = false;
        let mut open_uri: Option<&'static str> = None;

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let full_w = ui.available_width();
                let gap = 16.0_f32;
                let content_w = (full_w - 72.0).clamp(620.0, 1040.0);
                let left_pad = ((full_w - content_w) * 0.5).max(28.0);
                let col_w = ((content_w - gap) * 0.5).floor();

                ui.horizontal(|ui| {
                    ui.add_space(left_pad);
                    ui.vertical(|ui| {
                        ui.set_width(content_w);
                        ui.add_space(24.0);
                        ui.label(
                            RichText::new("Settings")
                                .font(semibold(27.0))
                                .color(pal.text),
                        );
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new("Tune LastSnap to fit the way you work. Changes are saved instantly.")
                                .font(regular(13.0))
                                .color(pal.text_secondary),
                        );
                        ui.add_space(18.0);

                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing = vec2(gap, 14.0);

                            // ================= LEFT COLUMN =================
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
                                ui.spacing_mut().item_spacing.y = 14.0;

                                // ---- Appearance -------------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Sun,
                                        "Appearance",
                                        "Monochrome, either way.",
                                    );
                                    ui.add_space(6.0);
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Theme",
                                        "Switch between ink black and paper white.",
                                        154.0,
                                        |ui| {
                                            let mut sel = if self.config.theme == ThemeMode::Dark {
                                                0
                                            } else {
                                                1
                                            };
                                            if segmented(
                                                ui,
                                                &pal,
                                                &["Dark", "Light"],
                                                &mut sel,
                                                150.0,
                                                34.0,
                                            ) {
                                                self.config.theme = if sel == 0 {
                                                    ThemeMode::Dark
                                                } else {
                                                    ThemeMode::Light
                                                };
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Launch at startup",
                                        "Start LastSnap quietly when you sign in to Windows.",
                                        48.0,
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.launch_at_startup);
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Keep running in the tray",
                                        "Closing the window hides it so shortcuts keep working.",
                                        48.0,
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.close_to_tray);
                                        },
                                    );
                                    // Last row: no divider underneath.
                                    let w = ui.available_width();
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(w, 60.0), Sense::hover());
                                    {
                                        let p = ui.painter();
                                        let tg = p.layout(
                                            "Print Screen key".to_string(),
                                            semibold(13.5),
                                            pal.text,
                                            w - 70.0,
                                        );
                                        let dg = p.layout(
                                            "Let Print Screen start a LastSnap capture too.".to_string(),
                                            regular(11.6),
                                            pal.text_secondary,
                                            w - 70.0,
                                        );
                                        p.galley(pos2(rect.left(), rect.top() + 9.0), tg, pal.text);
                                        p.galley(
                                            pos2(rect.left(), rect.top() + 30.0),
                                            dg,
                                            pal.text_secondary,
                                        );
                                    }
                                    let ctl = Rect::from_min_max(
                                        pos2(rect.right() - 48.0, rect.top() + 6.0),
                                        pos2(rect.right(), rect.bottom() - 6.0),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .id_salt("set-ctl-print")
                                            .max_rect(ctl)
                                            .layout(Layout::right_to_left(Align::Center)),
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.printscreen_capture);
                                        },
                                    );
                                });

                                // ---- Capture & saving -------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Capture,
                                        "Capture & saving",
                                        "Where your screenshots live.",
                                    );
                                    ui.add_space(6.0);
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Auto-save captures",
                                        "Write every marked-up capture to your folder automatically.",
                                        48.0,
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.auto_save);
                                        },
                                    );
                                    let dir_display = {
                                        let s = self.config.save_dir_path().to_string_lossy().to_string();
                                        if s.chars().count() > 64 {
                                            let tail: String =
                                                s.chars().rev().take(46).collect::<String>().chars().rev().collect();
                                            format!("…{}", tail)
                                        } else {
                                            s
                                        }
                                    };
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Save folder",
                                        &dir_display,
                                        100.0,
                                        |ui| {
                                            if button(
                                                ui,
                                                &pal,
                                                "Browse…",
                                                Some(Icon::Folder),
                                                ButtonKind::Secondary,
                                                0.0,
                                                32.0,
                                            )
                                            .on_hover_text("Pick another folder for saved captures")
                                            .clicked()
                                            {
                                                browse_dir = true;
                                            }
                                        },
                                    );
                                    let w = ui.available_width();
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(w, 50.0), Sense::hover());
                                    {
                                        let p = ui.painter();
                                        let tg = p.layout(
                                            "Default file name".to_string(),
                                            semibold(13.5),
                                            pal.text,
                                            w - 130.0,
                                        );
                                        let dg = p.layout(
                                            "LastSnap_2026-12-18_14-32-05.png".to_string(),
                                            regular(11.6),
                                            pal.text_secondary,
                                            w - 130.0,
                                        );
                                        p.galley(pos2(rect.left(), rect.top() + 9.0), tg, pal.text);
                                        p.galley(
                                            pos2(rect.left(), rect.top() + 30.0),
                                            dg,
                                            pal.text_secondary,
                                        );
                                    }
                                    let ctl = Rect::from_min_max(
                                        pos2(rect.right() - 104.0, rect.top() + 8.0),
                                        pos2(rect.right(), rect.bottom() - 4.0),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .id_salt("set-ctl-folder")
                                            .max_rect(ctl)
                                            .layout(Layout::right_to_left(Align::Center)),
                                        |ui| {
                                            if button(
                                                ui,
                                                &pal,
                                                "Open",
                                                None,
                                                ButtonKind::Ghost,
                                                0.0,
                                                32.0,
                                            )
                                            .on_hover_text("Open the save folder in File Explorer")
                                            .clicked()
                                            {
                                                open_folder = true;
                                            }
                                        },
                                    );
                                });

                                // ---- About ------------------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Bolt,
                                        "About LastSnap",
                                        "Native Rust · Windows 10 & 11",
                                    );
                                    ui.add_space(12.0);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                                        if button(
                                            ui,
                                            &pal,
                                            "Website",
                                            Some(Icon::External),
                                            ButtonKind::Secondary,
                                            0.0,
                                            34.0,
                                        )
                                        .clicked()
                                        {
                                            open_uri = Some(crate::WEBSITE);
                                        }
                                        if button(
                                            ui,
                                            &pal,
                                            "GitHub",
                                            Some(Icon::External),
                                            ButtonKind::Secondary,
                                            0.0,
                                            34.0,
                                        )
                                        .clicked()
                                        {
                                            open_uri = Some(crate::GITHUB);
                                        }
                                        if button(
                                            ui,
                                            &pal,
                                            "Config folder",
                                            Some(Icon::Folder),
                                            ButtonKind::Ghost,
                                            0.0,
                                            34.0,
                                        )
                                        .clicked()
                                        {
                                            let dir = Config::dir();
                                            let _ = std::fs::create_dir_all(&dir);
                                            let _ = open::that(&dir);
                                        }
                                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!("v{}", crate::APP_VERSION))
                                                    .font(mono(11.0))
                                                    .color(pal.text_muted),
                                            );
                                        });
                                    });
                                    ui.add_space(8.0);
                                    ui.label(
                                        RichText::new(
                                            "Everything runs on this PC. No accounts, no telemetry, no cloud.",
                                        )
                                        .font(regular(11.8))
                                        .color(pal.text_muted),
                                    );
                                });
                            });

                            // ================= RIGHT COLUMN =================
                            ui.vertical(|ui| {
                                ui.set_width(col_w);
                                ui.spacing_mut().item_spacing.y = 14.0;

                                // ---- Clipboard ---------------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Clipboard,
                                        "Clipboard",
                                        "History lives in memory only.",
                                    );
                                    ui.add_space(6.0);
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Ctrl+V palette",
                                        "Swap the plain paste for LastSnap's fast Rust palette in every app.",
                                        48.0,
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.replace_ctrl_v);
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Text history",
                                        "How many text clips to remember.",
                                        188.0,
                                        |ui| {
                                            let options = ["25", "60", "120", "250"];
                                            let values = [25usize, 60, 120, 250];
                                            let mut sel = values
                                                .iter()
                                                .position(|v| *v == self.config.history_limit)
                                                .unwrap_or(1);
                                            if segmented(ui, &pal, &options, &mut sel, 184.0, 34.0) {
                                                self.config.history_limit = values[sel];
                                            }
                                        },
                                    );
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Image history",
                                        "How many image clips to keep with thumbnails.",
                                        146.0,
                                        |ui| {
                                            let options = ["8", "16", "32"];
                                            let values = [8usize, 16, 32];
                                            let mut sel = values
                                                .iter()
                                                .position(|v| *v == self.config.image_history_limit)
                                                .unwrap_or(1);
                                            if segmented(ui, &pal, &options, &mut sel, 142.0, 34.0) {
                                                self.config.image_history_limit = values[sel];
                                            }
                                        },
                                    );
                                    let w = ui.available_width();
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                                    {
                                        let p = ui.painter();
                                        let tg = p.layout(
                                            "Clear history".to_string(),
                                            semibold(13.5),
                                            pal.text,
                                            w - 118.0,
                                        );
                                        let dg = p.layout(
                                            "Forget everything except pinned items.".to_string(),
                                            regular(11.6),
                                            pal.text_secondary,
                                            w - 118.0,
                                        );
                                        p.galley(pos2(rect.left(), rect.top() + 10.0), tg, pal.text);
                                        p.galley(
                                            pos2(rect.left(), rect.top() + 31.0),
                                            dg,
                                            pal.text_secondary,
                                        );
                                    }
                                    let ctl = Rect::from_min_max(
                                        pos2(rect.right() - 96.0, rect.top() + 8.0),
                                        pos2(rect.right(), rect.bottom() - 6.0),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .id_salt("set-ctl-clear")
                                            .max_rect(ctl)
                                            .layout(Layout::right_to_left(Align::Center)),
                                        |ui| {
                                            if button(
                                                ui,
                                                &pal,
                                                "Clear",
                                                Some(Icon::Trash),
                                                ButtonKind::Danger,
                                                0.0,
                                                34.0,
                                            )
                                            .clicked()
                                            {
                                                clear_history = true;
                                            }
                                        },
                                    );
                                });

                                // ---- Text recognition -------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Ocr,
                                        "Text recognition",
                                        "Windows OCR · every installed language.",
                                    );
                                    ui.add_space(10.0);
                                    let auto_sel = self.config.ocr_language.is_none();
                                    if language_radio_row(
                                        ui,
                                        &pal,
                                        "Automatic",
                                        "best match",
                                        auto_sel,
                                    ) {
                                        self.config.ocr_language = None;
                                    }
                                    let langs = self.ocr_langs.clone();
                                    if langs.is_empty() {
                                        ui.label(
                                            RichText::new(
                                                "No OCR languages found. Add one in Windows Settings → Language & region, then restart LastSnap.",
                                            )
                                            .font(regular(12.0))
                                            .color(pal.text_secondary),
                                        );
                                        ui.add_space(4.0);
                                    }
                                    for lang in &langs {
                                        let selected = self
                                            .config
                                            .ocr_language
                                            .as_deref()
                                            .map(|t| t.eq_ignore_ascii_case(&lang.tag))
                                            .unwrap_or(false);
                                        if language_radio_row(
                                            ui,
                                            &pal,
                                            &lang.name,
                                            &lang.tag,
                                            selected,
                                        ) {
                                            self.config.ocr_language = Some(lang.tag.clone());
                                        }
                                    }
                                    ui.add_space(4.0);
                                    settings_row(
                                        ui,
                                        &pal,
                                        "Auto-copy recognized text",
                                        "Copy OCR text to the clipboard as soon as it's ready.",
                                        48.0,
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.ocr_auto_copy);
                                        },
                                    );
                                    let w = ui.available_width();
                                    let (rect, _) =
                                        ui.allocate_exact_size(vec2(w, 56.0), Sense::hover());
                                    {
                                        let p = ui.painter();
                                        let tg = p.layout(
                                            "Show word boxes".to_string(),
                                            semibold(13.5),
                                            pal.text,
                                            w - 70.0,
                                        );
                                        let dg = p.layout(
                                            "Outline each recognized line on the canvas.".to_string(),
                                            regular(11.6),
                                            pal.text_secondary,
                                            w - 70.0,
                                        );
                                        p.galley(pos2(rect.left(), rect.top() + 9.0), tg, pal.text);
                                        p.galley(
                                            pos2(rect.left(), rect.top() + 30.0),
                                            dg,
                                            pal.text_secondary,
                                        );
                                    }
                                    let ctl = Rect::from_min_max(
                                        pos2(rect.right() - 48.0, rect.top() + 6.0),
                                        pos2(rect.right(), rect.bottom() - 6.0),
                                    );
                                    ui.scope_builder(
                                        UiBuilder::new()
                                            .id_salt("set-ctl-ocr-boxes")
                                            .max_rect(ctl)
                                            .layout(Layout::right_to_left(Align::Center)),
                                        |ui| {
                                            toggle(ui, &pal, &mut self.config.show_ocr_boxes);
                                        },
                                    );
                                });

                                // ---- Shortcuts card ---------------------
                                theme::card_frame(&pal, 16, 16).show(ui, |ui| {
                                    ui.set_width(col_w - 32.0);
                                    settings_card_header(
                                        ui,
                                        &pal,
                                        Icon::Bolt,
                                        "Shortcuts",
                                        "Global ones work from any app.",
                                    );
                                    ui.add_space(8.0);
                                    let rows: [(&str, &[&str]); 5] = [
                                        ("Capture region", &["Ctrl", "Shift", "S"]),
                                        ("Clipboard palette", &["Ctrl", "Shift", "V"]),
                                        ("Search clipboard", &["Ctrl", "F"]),
                                        ("Copy capture", &["Ctrl", "C"]),
                                        ("Save capture", &["Ctrl", "S"]),
                                    ];
                                    for (label, keys) in rows {
                                        shortcut_row(ui, &pal, label, Some(keys), None);
                                    }
                                    ui.add_space(4.0);
                                });
                            });
                        });
                        ui.add_space(26.0);
                    });
                });
            });

        if browse_dir {
            let start = self.config.save_dir_path();
            if let Some(dir) = rfd::FileDialog::new()
                .set_title("Choose a folder for saved captures")
                .set_directory(if start.exists() {
                    start.clone()
                } else {
                    Config::dir()
                })
                .pick_folder()
            {
                self.config.save_dir = dir.to_string_lossy().to_string();
                self.refresh_recent(ctx);
                self.set_toast("Save folder updated", false);
            }
        }
        if open_folder {
            let dir = self.config.save_dir_path();
            let _ = std::fs::create_dir_all(&dir);
            let _ = open::that(&dir);
        }
        if let Some(uri) = open_uri {
            platform::open_uri(uri);
        }
        if clear_history {
            let remaining = {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                g.clear();
                g.items.len()
            };
            self.refresh_clip_rows(ctx);
            self.set_toast(
                if remaining == 0 {
                    "Clipboard history cleared".to_string()
                } else {
                    format!("Cleared unpinned items · {} pinned kept", remaining)
                },
                false,
            );
        }

        // ---- Apply side effects of changed settings -------------------------
        let after = SettingsSnapshot::capture(&self.config);
        let mut changed = false;
        if before.theme != after.theme {
            self.pal = theme::apply_theme(ctx, self.config.theme);
            changed = true;
        }
        if before.launch_at_startup != after.launch_at_startup {
            if let Err(e) = platform::set_startup(self.config.launch_at_startup) {
                self.set_toast(format!("Could not update startup: {}", e), true);
            }
            changed = true;
        }
        if before.printscreen_capture != after.printscreen_capture {
            let on = self.config.printscreen_capture;
            let mut ok = true;
            if let Some(hk) = self.hotkeys.as_mut() {
                hk.set_printscreen(on);
                if on && !hk.printscreen_ok {
                    ok = false;
                }
            }
            if on && !ok {
                self.set_toast(
                    "Print Screen is taken by Windows — turn off screen-snip in Windows Settings",
                    true,
                );
            }
            changed = true;
        }
        if before.replace_ctrl_v != after.replace_ctrl_v {
            if self.config.replace_ctrl_v {
                if self.hook.is_none() {
                    self.hook = CtrlVHook::start();
                }
                if self.hook.is_some() {
                    self.set_toast("Ctrl+V now opens the LastSnap palette", false);
                } else {
                    self.config.replace_ctrl_v = false;
                    self.set_toast("Could not install the Ctrl+V hook", true);
                }
            } else if let Some(mut h) = self.hook.take() {
                h.stop();
                self.set_toast("Ctrl+V is back to normal paste", false);
            }
            changed = true;
        }
        if before.history_limit != after.history_limit
            || before.image_history_limit != after.image_history_limit
        {
            {
                let mut g = self.clipboard.lock().unwrap_or_else(|e| e.into_inner());
                g.set_limits(self.config.history_limit, self.config.image_history_limit);
            }
            changed = true;
            self.refresh_clip_rows(ctx);
        }
        if before.ocr_language != after.ocr_language {
            changed = true;
        }
        if changed {
            self.save_config();
            ctx.request_repaint();
        }
    }
}

// ---------------------------------------------------------------------------
// Palette (the Ctrl+V popup)
// ---------------------------------------------------------------------------

impl LastSnapApp {
    fn show_palette(&mut self, ui: &mut Ui, ctx: &Context) {
        if self.palette.is_none() {
            return;
        }
        let pal = self.pal;
        let full = ui.max_rect();
        {
            let p = ui.painter();
            p.rect_filled(full, 0, pal.bg);
            let outer = full.shrink(5.0);
            p.rect_filled(outer, CornerRadius::same(18), pal.panel);
            p.rect_stroke(
                outer,
                CornerRadius::same(18),
                Stroke::new(1.0_f32, pal.border_strong),
                StrokeKind::Inside,
            );
            p.rect_stroke(
                full.shrink(0.5),
                0,
                Stroke::new(1.0_f32, pal.border),
                StrokeKind::Inside,
            );
        }

        if self.clip_ui.rows_version == 0 {
            self.refresh_clip_rows(ctx);
        }

        let Some(mut ps) = self.palette.take() else {
            return;
        };
        let outer = full.shrink(5.0);
        let pad = 14.0_f32;
        let search_rect = Rect::from_min_size(
            pos2(outer.left() + pad, outer.top() + pad),
            vec2(outer.width() - pad * 2.0, 50.0),
        );

        if ctx.memory(|m| m.focused().is_none()) {
            ps.focus_requested = true;
        }

        // ---- Search field ---------------------------------------------------
        let mut opts = ShapedInputOpts::new(Id::new("palette-search"), &pal, search_rect.width());
        opts.min_height = 50.0;
        opts.max_height = 50.0;
        opts.font_size = 16.0;
        opts.padding = vec2(42.0, 13.0);
        opts.radius = 13;
        opts.fill = pal.panel_soft;
        opts.border_focus = pal.border_strong;
        opts.placeholder = "Search your clipboard and paste…";
        opts.request_focus = ps.focus_requested;
        ps.focus_requested = false;
        ui.scope_builder(
            UiBuilder::new()
                .id_salt("palette-search-scope")
                .max_rect(search_rect)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                let _ = shaped_input(ui, &mut self.renderer, &mut ps.input, opts);
            },
        );
        paint_icon(
            ui.painter(),
            Rect::from_center_size(
                pos2(search_rect.left() + 23.0, search_rect.center().y),
                vec2(17.0, 17.0),
            ),
            Icon::Search,
            pal.text_muted,
            pal.panel_soft,
        );

        // ---- Keyboard (outside the input) -----------------------------------
        let (k_down, k_up, k_enter, k_esc) = ctx.input(|i| {
            (
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Escape),
            )
        });
        if ps.input.cancelled || k_esc {
            self.palette = Some(ps);
            self.close_palette(ctx, false, None);
            return;
        }

        let query_changed = ps.input.text != ps.last_query;
        if query_changed {
            ps.last_query = ps.input.text.clone();
            ps.selected = 0;
        }

        let q = ps.input.text.trim().to_lowercase();
        let filter = self.clip_ui.filter;
        let indices: Vec<usize> = self
            .clip_ui
            .rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                let pass = match filter {
                    1 => !row.is_image,
                    2 => row.is_image,
                    3 => row.pinned,
                    _ => true,
                };
                pass && (q.is_empty() || row.search.contains(&q))
            })
            .map(|(i, _)| i)
            .collect();
        let n = indices.len();
        if n == 0 {
            ps.selected = 0;
        } else {
            let cur = ps.selected.min(n - 1);
            if k_down {
                ps.selected = (cur + 1) % n;
                ps.scroll_to_selected = true;
            } else if k_up {
                ps.selected = (cur + n - 1) % n;
                ps.scroll_to_selected = true;
            } else {
                ps.selected = cur;
            }
        }

        let mut paste_id: Option<u64> = None;
        let activate = ps.input.submitted || k_enter;
        if activate && n > 0 {
            if let Some(&ri) = indices.get(ps.selected) {
                if let Some(row) = self.clip_ui.rows.get(ri) {
                    paste_id = Some(row.id);
                }
            }
        }

        // ---- List -----------------------------------------------------------
        let footer_h = 34.0_f32;
        let list_rect = Rect::from_min_max(
            pos2(outer.left() + 8.0, search_rect.bottom() + 8.0),
            pos2(outer.right() - 8.0, outer.bottom() - footer_h),
        );
        let selected = ps.selected;
        let scroll_flag = ps.scroll_to_selected;
        let rows = &self.clip_ui.rows;
        let blocks = &mut self.clip_ui.blocks;
        let thumbs = &self.clip_ui.thumbs;
        let renderer = &mut self.renderer;
        let mut scrolled = false;

        ui.scope_builder(
            UiBuilder::new()
                .id_salt("palette-list-scope")
                .max_rect(list_rect)
                .layout(Layout::top_down(Align::LEFT)),
            |ui| {
                ui.set_clip_rect(list_rect);
                if n == 0 {
                    let p = ui.painter();
                    let total = rows.len();
                    let c = pos2(list_rect.center().x, list_rect.center().y - 22.0);
                    p.circle_filled(c, 30.0, pal.panel_soft);
                    p.circle_stroke(c, 30.0, Stroke::new(1.0_f32, pal.border));
                    paint_icon(
                        p,
                        Rect::from_center_size(c, vec2(24.0, 24.0)),
                        if total == 0 { Icon::Clipboard } else { Icon::Search },
                        pal.text_secondary,
                        pal.panel_soft,
                    );
                    let (title, sub) = if total == 0 {
                        (
                            "Nothing to paste yet",
                            "Copy some text or an image in any app, then press Ctrl+V here.",
                        )
                    } else if !q.is_empty() {
                        (
                            "No matches",
                            "Try a shorter word — search looks inside the full clip.",
                        )
                    } else {
                        ("No items in this filter", "Clear the filter to see everything.")
                    };
                    p.text(
                        pos2(list_rect.center().x, c.y + 46.0),
                        Align2::CENTER_TOP,
                        title,
                        semibold(15.5),
                        pal.text,
                    );
                    p.text(
                        pos2(list_rect.center().x, c.y + 70.0),
                        Align2::CENTER_TOP,
                        sub,
                        regular(12.0),
                        pal.text_secondary,
                    );
                } else {
                    ScrollArea::vertical()
                        .id_salt("palette-list")
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let row_w = (list_rect.width() - 16.0).max(300.0);
                            ui.set_width(row_w);
                            for (pos, &ri) in indices.iter().enumerate() {
                                let row = &rows[ri];
                                let (rect, resp) =
                                    ui.allocate_exact_size(vec2(row_w, 58.0), Sense::click());
                                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                                let is_sel = pos == selected;
                                let hovered = resp.hovered();
                                if is_sel && scroll_flag && !scrolled {
                                    ui.scroll_to_rect(rect.expand2(vec2(0.0, 14.0)), Some(Align::Center));
                                    scrolled = true;
                                }
                                let p = ui.painter();
                                let fill = if is_sel {
                                    pal.panel_soft
                                } else if hovered {
                                    pal.hover
                                } else {
                                    Color32::TRANSPARENT
                                };
                                if fill != Color32::TRANSPARENT {
                                    p.rect_filled(rect, CornerRadius::same(12), fill);
                                }
                                if is_sel {
                                    p.rect_stroke(
                                        rect,
                                        CornerRadius::same(12),
                                        Stroke::new(1.0_f32, pal.border_strong),
                                        StrokeKind::Inside,
                                    );
                                }

                                // Leading tile (text) or thumbnail (image).
                                let tile = Rect::from_min_size(
                                    pos2(rect.left() + 12.0, rect.center().y - 16.0),
                                    vec2(32.0, 32.0),
                                );
                                let mut text_left = rect.left() + 54.0;
                                if row.is_image {
                                    let thumb_rect = Rect::from_min_size(
                                        pos2(rect.left() + 10.0, rect.top() + 8.0),
                                        vec2(70.0, 42.0),
                                    );
                                    p.rect_filled(thumb_rect, CornerRadius::same(8), pal.panel_soft);
                                    if let Some(tex) = thumbs.get(&(row.id, row.hash)) {
                                        paint_cover(
                                            p,
                                            tex,
                                            thumb_rect.shrink(2.0),
                                            row.thumb_dims.0.max(1),
                                            row.thumb_dims.1.max(1),
                                        );
                                    }
                                    p.rect_stroke(
                                        thumb_rect,
                                        CornerRadius::same(8),
                                        Stroke::new(1.0_f32, pal.border),
                                        StrokeKind::Inside,
                                    );
                                    text_left = rect.left() + 90.0;
                                } else {
                                    p.rect_filled(tile, CornerRadius::same(9), pal.panel_soft);
                                    p.rect_stroke(
                                        tile,
                                        CornerRadius::same(9),
                                        Stroke::new(1.0_f32, pal.border),
                                        StrokeKind::Inside,
                                    );
                                    paint_icon(
                                        p,
                                        Rect::from_center_size(tile.center(), vec2(15.0, 15.0)),
                                        Icon::Text,
                                        if is_sel { pal.text } else { pal.text_secondary },
                                        pal.panel_soft,
                                    );
                                }

                                let right_w = 86.0_f32;
                                let text_w = (rect.right() - right_w - text_left - 6.0).max(80.0);
                                if row.is_image {
                                    p.text(
                                        pos2(text_left, rect.top() + 11.0),
                                        Align2::LEFT_TOP,
                                        "Image",
                                        semibold(13.5),
                                        pal.text,
                                    );
                                    p.text(
                                        pos2(text_left, rect.top() + 31.0),
                                        Align2::LEFT_TOP,
                                        format!("{}  ·  {}", row.image_label, row.time_label),
                                        regular(12.0),
                                        pal.text_secondary,
                                    );
                                } else {
                                    let max_chars = ((text_w / 7.1) as usize).clamp(24, 140);
                                    let preview = crate::widgets::truncate_chars(&row.preview, max_chars);
                                    let block = blocks.entry(row.id).or_insert_with(ShapedBlock::new);
                                    if let Some((tex, size, _rtl)) = block.ensure(
                                        ctx,
                                        renderer,
                                        Id::new(("pal-block", row.id)),
                                        &preview,
                                        13.5,
                                        pal.text,
                                        text_w,
                                    ) {
                                        let pos = pos2(text_left, rect.top() + 9.0);
                                        let clip = Rect::from_min_max(
                                            pos2(text_left - 2.0, rect.top() + 6.0),
                                            pos2(text_left + text_w + 4.0, rect.top() + 36.0),
                                        );
                                        p.with_clip_rect(clip).image(
                                            tex.id(),
                                            Rect::from_min_size(pos, size),
                                            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                            Color32::WHITE,
                                        );
                                    }
                                    p.text(
                                        pos2(text_left, rect.top() + 36.0),
                                        Align2::LEFT_TOP,
                                        format!(
                                            "{}  ·  {} chars",
                                            row.time_label,
                                            fmt_count(row.chars)
                                        ),
                                        regular(11.2),
                                        pal.text_muted,
                                    );
                                }

                                // Right side: pin marker, or Enter hint for the selection.
                                if row.pinned {
                                    paint_icon(
                                        p,
                                        Rect::from_center_size(
                                            pos2(rect.right() - 22.0, rect.center().y),
                                            vec2(14.0, 14.0),
                                        ),
                                        Icon::Pin,
                                        pal.text_secondary,
                                        fill,
                                    );
                                }
                                if is_sel && paste_id.is_none() {
                                    let g = p.layout_no_wrap(
                                        "paste".to_string(),
                                        semibold(10.5),
                                        pal.text_secondary,
                                    );
                                    let chip_w = 19.0 + g.size().x + 10.0;
                                    let chip = Rect::from_center_size(
                                        pos2(rect.right() - 10.0 - chip_w * 0.5, rect.center().y),
                                        vec2(chip_w, 22.0),
                                    );
                                    p.rect_filled(chip, CornerRadius::same(7), pal.panel);
                                    p.rect_stroke(
                                        chip,
                                        CornerRadius::same(7),
                                        Stroke::new(1.0_f32, pal.border),
                                        StrokeKind::Inside,
                                    );
                                    paint_enter_glyph(
                                        p,
                                        pos2(chip.left() + 12.0, chip.center().y),
                                        11.0,
                                        pal.text_secondary,
                                    );
                                    p.galley(
                                        pos2(
                                            chip.left() + 20.0,
                                            chip.center().y - g.size().y * 0.5,
                                        ),
                                        g,
                                        pal.text_secondary,
                                    );
                                }

                                if resp.clicked() {
                                    paste_id = Some(row.id);
                                }
                            }
                            ui.add_space(6.0);
                        });
                }
            },
        );

        // ---- Footer ---------------------------------------------------------
        {
            let p = ui.painter();
            let fy = outer.bottom() - footer_h * 0.5 - 1.0;
            let mut x = outer.left() + pad + 4.0;
            // (key kind, label): 0 = up/down arrows, 1 = return arrow, 2 = text key.
            let hints: [(u8, &str, &str); 3] = [(0, "", "navigate"), (1, "", "paste"), (2, "esc", "close")];
            for (kind, key, label) in hints {
                let kg = if kind == 2 {
                    Some(p.layout_no_wrap(key.to_string(), semibold(10.5), pal.text_secondary))
                } else {
                    None
                };
                let kw = match &kg {
                    Some(g) => (g.size().x + 12.0).max(22.0),
                    None => 26.0,
                };
                let kr = Rect::from_center_size(pos2(x + kw * 0.5, fy), vec2(kw, 20.0));
                p.rect_filled(kr, CornerRadius::same(6), pal.panel_soft);
                p.rect_stroke(
                    kr,
                    CornerRadius::same(6),
                    Stroke::new(1.0_f32, pal.border),
                    StrokeKind::Inside,
                );
                match &kg {
                    Some(g) => {
                        p.galley(
                            pos2(kr.center().x - g.size().x * 0.5, fy - g.size().y * 0.5),
                            g.clone(),
                            pal.text_secondary,
                        );
                    }
                    None if kind == 0 => paint_updown_glyph(p, kr.center(), 13.0, pal.text_secondary),
                    None => paint_enter_glyph(p, kr.center(), 12.0, pal.text_secondary),
                }
                x += kw + 5.0;
                let lg = p.layout_no_wrap(label.to_string(), regular(11.2), pal.text_muted);
                let lg_w = lg.size().x;
                let lg_h = lg.size().y;
                p.galley(pos2(x, fy - lg_h * 0.5), lg, pal.text_muted);
                x += lg_w + 16.0;
            }
            let count_text = if n == 0 {
                format!("{} in history", self.clip_ui.rows.len())
            } else if q.is_empty() {
                format!("{} items", self.clip_ui.rows.len())
            } else {
                format!("{} of {} match", n, self.clip_ui.rows.len())
            };
            p.text(
                pos2(outer.right() - pad - 4.0, fy),
                Align2::RIGHT_CENTER,
                count_text,
                regular(11.2),
                pal.text_muted,
            );
        }

        if let Some(id) = paste_id {
            self.palette = Some(ps);
            self.close_palette(ctx, true, Some(id));
            return;
        }

        self.palette = Some(ps);
        ctx.request_repaint_after(Duration::from_millis(120));
    }
}





