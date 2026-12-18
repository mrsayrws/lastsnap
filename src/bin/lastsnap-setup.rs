//! LastSnap installer / uninstaller.
//!
//! A single small executable plays both roles:
//!   * `LastSnap-Setup-<version>.exe` is this host binary with a copy of
//!     `LastSnap.exe` appended, followed by a 24-byte trailer
//!     (`payload_len: u64 LE` + `LASTSNAPPAYLOAD1`).
//!   * On install it extracts the app, writes an `Uninstall.exe` (this host
//!     binary without the appended payload), shortcuts, registry entries and
//!     the user's chosen settings.
//!   * `Uninstall.exe --uninstall` removes everything again. `--silent` skips
//!     the UI in both modes so the installer can be driven by scripts.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui::{
    self, pos2, vec2, Align, Align2, Context, CornerRadius, CursorIcon, Layout, Rect, RichText,
    ScrollArea, Sense, Stroke, StrokeKind, Ui, ViewportCommand,
};
use lastsnap::config::{Config, ThemeMode};
use lastsnap::platform;
use lastsnap::theme::{
    self, badge, button, card_frame, paint_icon, paint_logo, regular, semibold, toggle, ButtonKind,
    Icon, Palette,
};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use winreg::enums::*;
use winreg::RegKey;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const TRAILER_MAGIC: &[u8; 16] = b"LASTSNAPPAYLOAD1";
const TRAILER_LEN: usize = 24;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\LastSnap";
const CAPS_KEY: &str = "Software\\LastSnap\\Capabilities";
const APP_PATHS_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\App Paths\\LastSnap.exe";
const PROGID: &str = "LastSnap.Image";
const IMAGE_EXTS: [&str; 6] = [".png", ".jpg", ".jpeg", ".bmp", ".webp", ".gif"];
const SCOPE_FILE: &str = "install.txt";

/// Where LastSnap is installed: for the current account only, or for every
/// account on the PC (Program Files, common shortcuts, HKLM registration).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Scope {
    User,
    Machine,
}

impl Scope {
    fn is_machine(self) -> bool {
        matches!(self, Scope::Machine)
    }

    fn root(self) -> RegKey {
        RegKey::predef(if self.is_machine() {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        })
    }

    fn default_dest(self) -> PathBuf {
        if self.is_machine() {
            machine_dest()
        } else {
            default_dest()
        }
    }

    fn label(self) -> &'static str {
        if self.is_machine() {
            "all users"
        } else {
            "your account"
        }
    }
}

// ---------------------------------------------------------------------------
// Command line
// ---------------------------------------------------------------------------

#[derive(Default, Clone)]
struct Args {
    uninstall: bool,
    silent: bool,
    keep_settings: bool,
    dir: Option<PathBuf>,
    scope: Option<Scope>,
    /// Internal: this process was started elevated by the setup UI and should
    /// begin installing (or uninstalling) immediately.
    elevated_install: bool,
    elevated_uninstall: bool,
    no_startup: bool,
    no_tray: bool,
    no_desktop: bool,
    no_printscreen: bool,
    ctrl_v: bool,
    no_viewer: bool,
    remove_snip: bool,
    remove_photos: bool,
}

fn parse_args() -> Args {
    let mut a = Args::default();
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let mut i = 0;
    while i < argv.len() {
        match argv[i].as_str() {
            "--uninstall" => a.uninstall = true,
            "--silent" | "--quiet" => a.silent = true,
            "--keep-settings" => a.keep_settings = true,
            "--machine" | "--all-users" => a.scope = Some(Scope::Machine),
            "--user" | "--current-user" => a.scope = Some(Scope::User),
            "--elevated-install" => a.elevated_install = true,
            "--elevated-uninstall" => a.elevated_uninstall = true,
            "--no-startup" => a.no_startup = true,
            "--no-tray" => a.no_tray = true,
            "--no-desktop" => a.no_desktop = true,
            "--no-printscreen" => a.no_printscreen = true,
            "--ctrl-v" => a.ctrl_v = true,
            "--no-viewer" => a.no_viewer = true,
            "--remove-snip" => a.remove_snip = true,
            "--remove-photos" => a.remove_photos = true,
            "--dir" => {
                if let Some(v) = argv.get(i + 1) {
                    a.dir = Some(PathBuf::from(v));
                    i += 1;
                }
            }
            s if s.starts_with("--dir=") => {
                a.dir = Some(PathBuf::from(&s[6..]));
            }
            _ => {}
        }
        i += 1;
    }
    a
}

// ---------------------------------------------------------------------------
// Self-extracting bundle
// ---------------------------------------------------------------------------

struct Bundle {
    /// The full LastSnap.exe payload.
    app: Vec<u8>,
    /// This installer without the appended payload (becomes Uninstall.exe).
    host: Vec<u8>,
}

fn load_bundle() -> Result<Bundle, String> {
    let self_exe = std::env::current_exe().map_err(|e| format!("Cannot locate installer: {}", e))?;
    let bytes = std::fs::read(&self_exe).map_err(|e| format!("Cannot read installer: {}", e))?;
    if bytes.len() < TRAILER_LEN + 64 {
        return Err("This copy of setup has no LastSnap payload attached.".into());
    }
    let t = &bytes[bytes.len() - TRAILER_LEN..];
    if &t[8..24] != TRAILER_MAGIC {
        return Err("This copy of setup has no LastSnap payload attached.".into());
    }
    let len = u64::from_le_bytes(t[0..8].try_into().unwrap_or([0; 8])) as usize;
    if len == 0 || bytes.len() < TRAILER_LEN + len {
        return Err("The LastSnap payload is damaged. Please download setup again.".into());
    }
    let start = bytes.len() - TRAILER_LEN - len;
    Ok(Bundle {
        app: bytes[start..start + len].to_vec(),
        host: bytes[..start].to_vec(),
    })
}

// ---------------------------------------------------------------------------
// Filesystem, registry and shell helpers
// ---------------------------------------------------------------------------

fn default_dest() -> PathBuf {
    dirs::data_local_dir()
        .or_else(|| std::env::var_os("LOCALAPPDATA").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("Programs")
        .join("LastSnap")
}

fn machine_dest() -> PathBuf {
    std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("ProgramW6432").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("C:\\Program Files"))
        .join("LastSnap")
}

fn program_data_dir() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"))
}

fn public_desktop_dir() -> PathBuf {
    std::env::var_os("PUBLIC")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\Users\\Public"))
        .join("Desktop")
}

fn start_menu_folder(scope: Scope) -> PathBuf {
    let base = if scope.is_machine() {
        program_data_dir()
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
    } else {
        platform::start_menu_dir()
    };
    base.join("LastSnap")
}

fn desktop_shortcut(scope: Scope) -> Option<PathBuf> {
    if scope.is_machine() {
        Some(public_desktop_dir().join("LastSnap.lnk"))
    } else {
        dirs::desktop_dir().map(|d| d.join("LastSnap.lnk"))
    }
}

fn is_elevated() -> bool {
    unsafe { windows::Win32::UI::Shell::IsUserAnAdmin().as_bool() }
}

fn shell_execute_runas(exe: &Path, arguments: &str) -> Result<(), String> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let file = HSTRING::from(exe.to_string_lossy().to_string());
    let params = HSTRING::from(arguments.to_string());
    let result = unsafe {
        windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::w!("runas"),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize > 32 {
        Ok(())
    } else {
        Err("Administrator permission was declined or could not be granted. Nothing was changed.".into())
    }
}

/// Starts `exe` as the signed-in user. When setup is running elevated (an
/// all-users install), a direct spawn would inherit the admin token; going
/// through Explorer and a temporary shortcut starts it normally instead.
fn launch_app(exe: &Path, args: &str) {
    if !is_elevated() {
        let mut cmd = std::process::Command::new(exe);
        for a in args.split_whitespace() {
            cmd.arg(a);
        }
        let _ = cmd.spawn();
        return;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let lnk = std::env::temp_dir().join(format!("LastSnap-launch-{}-{}.lnk", std::process::id(), stamp));
    if platform::create_shortcut(&lnk, exe, args, "LastSnap").is_ok() {
        let _ = std::process::Command::new("explorer.exe").arg(&lnk).spawn();
        // Explorer opens the shortcut asynchronously. Let it finish reading
        // the file before a detached helper removes it a few seconds later;
        // deleting it immediately can race with a busy Explorer and leave
        // LastSnap never started after setup finishes.
        let cleanup = format!(
            "ping -n 6 127.0.0.1 >nul & del /f /q \"{}\"",
            lnk.display()
        );
        let _ = std::process::Command::new("cmd.exe")
            .raw_arg(format!("/C {}", cleanup))
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    } else {
        let mut cmd = std::process::Command::new(exe);
        for a in args.split_whitespace() {
            cmd.arg(a);
        }
        let _ = cmd.spawn();
    }
}

fn write_scope_file(dest: &Path, scope: Scope) -> Result<(), String> {
    std::fs::write(
        dest.join(SCOPE_FILE),
        if scope.is_machine() { "machine\n" } else { "user\n" },
    )
    .map_err(|e| format!("Could not write the install scope: {}", e))
}

fn read_scope_file(dest: &Path) -> Option<Scope> {
    let text = std::fs::read_to_string(dest.join(SCOPE_FILE)).ok()?;
    match text.trim().to_ascii_lowercase().as_str() {
        "machine" => Some(Scope::Machine),
        "user" => Some(Scope::User),
        _ => None,
    }
}

fn kill_lastsnap() {
    let _ = std::process::Command::new("taskkill")
        .args(["/F", "/IM", "LastSnap.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    std::thread::sleep(Duration::from_millis(350));
}

fn remove_with_retry(path: &Path) -> std::io::Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let mut last = Ok(());
    for _ in 0..12 {
        match std::fs::remove_file(path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => {
                last = Err(e);
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
    last
}

fn write_installed_file(dest: &Path, name: &str, bytes: &[u8], retries: bool) -> Result<PathBuf, String> {
    let target = dest.join(name);
    let tmp = dest.join(format!("{}.new", name));
    let _ = std::fs::remove_file(&tmp);
    std::fs::write(&tmp, bytes).map_err(|e| format!("Could not write {}: {}", target.display(), e))?;
    if target.exists() {
        let mut last = String::new();
        let attempts = if retries { 15 } else { 1 };
        for _ in 0..attempts {
            match std::fs::remove_file(&target) {
                Ok(()) => {
                    last.clear();
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    last.clear();
                    break;
                }
                Err(e) => {
                    last = e.to_string();
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
        if !last.is_empty() {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!(
                "Could not replace {} ({}). Close LastSnap and try again.",
                target.display(),
                last
            ));
        }
    }
    std::fs::rename(&tmp, &target)
        .map_err(|e| format!("Could not finish writing {}: {}", target.display(), e))?;
    Ok(target)
}

fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

fn set_run_entry(enabled: bool, exe: &Path) {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok((key, _)) = hkcu.create_subkey(RUN_KEY) else {
        return;
    };
    if enabled {
        let _ = key.set_value("LastSnap", &format!("{} --background", quoted(exe)));
    } else {
        let _ = key.delete_value("LastSnap");
    }
}

fn write_uninstall_entry(scope: Scope, dest: &Path, exe: &Path, size_kb: u32) {
    let Ok((key, _)) = scope.root().create_subkey(UNINSTALL_KEY) else {
        return;
    };
    let uninstaller = dest.join("Uninstall.exe");
    let _ = key.set_value("DisplayName", &"LastSnap");
    let _ = key.set_value("DisplayVersion", &VERSION);
    let _ = key.set_value("Publisher", &"LastSnap");
    let _ = key.set_value("Comments", &"The last screenshot app you'll ever need.");
    let _ = key.set_value("URLInfoAbout", &"https://mrsayrws.github.io/lastsnap/");
    let _ = key.set_value("HelpLink", &"https://github.com/mrsayrws/lastsnap");
    let _ = key.set_value("DisplayIcon", &format!("{},0", quoted(exe)));
    let _ = key.set_value("InstallLocation", &dest.to_string_lossy().to_string());
    let _ = key.set_value("UninstallString", &format!("{} --uninstall", quoted(&uninstaller)));
    let _ = key.set_value("QuietUninstallString", &format!("{} --uninstall --silent", quoted(&uninstaller)));
    // Windows Settings > Apps > LastSnap > Modify opens LastSnap's own
    // Settings page, so the app behaves like a built-in Windows feature.
    let _ = key.set_value("ModifyPath", &format!("{} --view=settings", quoted(exe)));
    let _ = key.set_value("NoModify", &0u32);
    let _ = key.set_value("NoRepair", &1u32);
    let _ = key.set_value("EstimatedSize", &size_kb.max(1));
}

fn delete_reg_tree(scope: Scope, path: &str) {
    let _ = scope.root().delete_subkey_all(path);
}

/// Registers LastSnap as an image viewer so it appears in "Open with" and in
/// Settings > Default apps. The user still picks the default in Windows.
fn register_viewer(scope: Scope, exe: &Path) {
    let root = scope.root();
    let exe_q = quoted(exe);
    let icon = format!("{},0", exe_q);
    let open_cmd = format!("{} \"%1\"", exe_q);

    if let Ok((k, _)) = root.create_subkey(format!("Software\\Classes\\{}", PROGID)) {
        let _ = k.set_value("", &"LastSnap Image");
        let _ = k.set_value("FriendlyTypeName", &"LastSnap Image");
        if let Ok((di, _)) = k.create_subkey("DefaultIcon") {
            let _ = di.set_value("", &icon);
        }
        if let Ok((cmd, _)) = k.create_subkey("shell\\open\\command") {
            let _ = cmd.set_value("", &open_cmd);
        }
    }

    let app_key = "Software\\Classes\\Applications\\LastSnap.exe";
    if let Ok((k, _)) = root.create_subkey(app_key) {
        let _ = k.set_value("FriendlyAppName", &"LastSnap");
        let _ = k.set_value("ApplicationDescription", &"Screenshot, annotate and OCR with LastSnap");
        if let Ok((di, _)) = k.create_subkey("DefaultIcon") {
            let _ = di.set_value("", &icon);
        }
        if let Ok((cmd, _)) = k.create_subkey("shell\\open\\command") {
            let _ = cmd.set_value("", &open_cmd);
        }
        if let Ok((st, _)) = k.create_subkey("SupportedTypes") {
            for ext in IMAGE_EXTS {
                let _ = st.set_value(ext, &"");
            }
        }
    }

    if let Ok((caps, _)) = root.create_subkey(CAPS_KEY) {
        let _ = caps.set_value("ApplicationName", &"LastSnap");
        let _ = caps.set_value("ApplicationDescription", &"Screenshot, annotate and OCR with LastSnap");
        let _ = caps.set_value("ApplicationIcon", &icon);
        if let Ok((fa, _)) = caps.create_subkey("FileAssociations") {
            for ext in IMAGE_EXTS {
                let _ = fa.set_value(ext, &PROGID);
            }
        }
    }
    if let Ok((ra, _)) = root.create_subkey("Software\\RegisteredApplications") {
        let _ = ra.set_value("LastSnap", &CAPS_KEY);
    }

    // Makes "LastSnap" work from Win+R and Start search, like a system app.
    if let Ok((ap, _)) = root.create_subkey(APP_PATHS_KEY) {
        let _ = ap.set_value("", &exe.to_string_lossy().to_string());
        let _ = ap.set_value("Path", &exe.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
    }
}

fn unregister_viewer(scope: Scope) {
    delete_reg_tree(scope, "Software\\Classes\\LastSnap.Image");
    delete_reg_tree(scope, "Software\\Classes\\Applications\\LastSnap.exe");
    delete_reg_tree(scope, "Software\\LastSnap");
    delete_reg_tree(scope, APP_PATHS_KEY);
    if let Ok(ra) = scope
        .root()
        .open_subkey_with_flags("Software\\RegisteredApplications", KEY_ALL_ACCESS)
    {
        let _ = ra.delete_value("LastSnap");
    }
}

fn installed_location() -> Option<PathBuf> {
    [Scope::Machine, Scope::User]
        .into_iter()
        .find_map(|scope| {
            scope
                .root()
                .open_subkey(UNINSTALL_KEY)
                .and_then(|k| k.get_value::<String, _>("InstallLocation"))
                .ok()
                .map(PathBuf::from)
                .filter(|p| !p.as_os_str().is_empty())
        })
}

fn installed_version() -> Option<String> {
    [Scope::Machine, Scope::User]
        .into_iter()
        .find_map(|scope| {
            scope
                .root()
                .open_subkey(UNINSTALL_KEY)
                .and_then(|k| k.get_value::<String, _>("DisplayVersion"))
                .ok()
        })
}

fn installed_scope() -> Option<Scope> {
    [Scope::Machine, Scope::User].into_iter().find(|scope| {
        scope
            .root()
            .open_subkey(UNINSTALL_KEY)
            .is_ok()
    })
}

fn schedule_self_delete(exe: &Path, dir: &Path) {
    use std::os::windows::process::CommandExt as _;
    let cmd = format!(
        "ping -n 2 127.0.0.1 >nul & del /f /q \"{}\" & rmdir \"{}\"",
        exe.display(),
        dir.display()
    );
    let _ = std::process::Command::new("cmd.exe")
        .raw_arg(format!("/C {}", cmd))
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

// ---------------------------------------------------------------------------
// Worker: install
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct InstallOpts {
    dest: PathBuf,
    scope: Scope,
    startup: bool,
    tray: bool,
    desktop: bool,
    printscreen: bool,
    ctrl_v: bool,
    default_viewer: bool,
    remove_snip: bool,
    remove_photos: bool,
}

impl InstallOpts {
    fn recommended(dest: PathBuf, scope: Scope) -> Self {
        Self {
            dest,
            scope,
            startup: true,
            tray: true,
            desktop: true,
            printscreen: true,
            ctrl_v: false,
            default_viewer: true,
            remove_snip: false,
            remove_photos: false,
        }
    }
}

fn scope_install_location(scope: Scope) -> Option<PathBuf> {
    scope
        .root()
        .open_subkey(UNINSTALL_KEY)
        .and_then(|k| k.get_value::<String, _>("InstallLocation"))
        .ok()
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
}

fn remove_shortcuts(scope: Scope) {
    let _ = std::fs::remove_dir_all(start_menu_folder(scope));
    // Older builds put the shortcut directly in Programs.
    let _ = std::fs::remove_file(platform::start_menu_dir().join("LastSnap.lnk"));
    if let Some(desk) = desktop_shortcut(scope) {
        let _ = std::fs::remove_file(desk);
    }
}

/// When switching from a per-user install to an all-users install, remove the
/// old copy so Windows does not show two LastSnap entries.
fn cleanup_previous_user_copy(new_dest: &Path) {
    if !is_elevated() {
        return;
    }
    let Some(old_dest) = scope_install_location(Scope::User) else {
        return;
    };
    if same_file(&old_dest, new_dest) {
        return;
    }
    remove_shortcuts(Scope::User);
    unregister_viewer(Scope::User);
    delete_reg_tree(Scope::User, UNINSTALL_KEY);
    for name in ["LastSnap.exe", "Uninstall.exe", "install.txt"] {
        let _ = remove_with_retry(&old_dest.join(name));
    }
    let _ = std::fs::remove_dir(&old_dest);
}

#[derive(Default)]
struct Progress {
    label: String,
    frac: f32,
    log: Vec<String>,
}

fn set_label(prog: &Arc<Mutex<Progress>>, label: &str) {
    if let Ok(mut p) = prog.lock() {
        p.label = label.to_string();
    }
}

fn complete_step(prog: &Arc<Mutex<Progress>>, done: &mut f32, total: f32, label: &str) {
    *done += 1.0;
    if let Ok(mut p) = prog.lock() {
        p.log.push(label.to_string());
        p.frac = (*done / total).clamp(0.0, 1.0);
    }
}

fn run_install(bundle: &Bundle, opts: &InstallOpts, prog: &Arc<Mutex<Progress>>) -> Result<(), String> {
    let total = 5.0
        + if opts.tray { 1.0 } else { 0.0 }
        + if opts.remove_snip { 1.0 } else { 0.0 }
        + if opts.remove_photos { 1.0 } else { 0.0 };
    let mut done = 0.0_f32;
    let dest = opts.dest.clone();
    let scope = opts.scope;
    let desc = "LastSnap - screenshot, annotate and OCR";

    let label = "Stopping any running copy";
    set_label(prog, label);
    kill_lastsnap();
    complete_step(prog, &mut done, total, label);

    let label = if scope.is_machine() {
        "Copying LastSnap.exe to Program Files"
    } else {
        "Copying LastSnap.exe"
    };
    set_label(prog, label);
    std::fs::create_dir_all(&dest)
        .map_err(|e| format!("Could not create {}: {}", dest.display(), e))?;
    let exe = write_installed_file(&dest, "LastSnap.exe", &bundle.app, true)?;
    let uninstaller = write_installed_file(&dest, "Uninstall.exe", &bundle.host, true)?;
    write_scope_file(&dest, scope)?;
    complete_step(prog, &mut done, total, label);

    let label = "Creating Start menu entries";
    set_label(prog, label);
    let folder = start_menu_folder(scope);
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("Could not create {}: {}", folder.display(), e))?;
    platform::create_shortcut(&folder.join("LastSnap.lnk"), &exe, "", desc)
        .map_err(|e| format!("Could not create the Start Menu shortcut: {}", e))?;
    let _ = platform::create_shortcut(
        &folder.join("LastSnap Settings.lnk"),
        &exe,
        "--view=settings",
        "LastSnap settings - theme, OCR languages, startup and clipboard",
    );
    let _ = platform::create_shortcut(
        &folder.join("Uninstall LastSnap.lnk"),
        &uninstaller,
        "--uninstall",
        "Uninstall LastSnap",
    );
    // Remove the old flat shortcut from earlier builds.
    let _ = std::fs::remove_file(platform::start_menu_dir().join("LastSnap.lnk"));
    if let Some(desk) = desktop_shortcut(scope) {
        if opts.desktop {
            let _ = platform::create_shortcut(&desk, &exe, "", desc);
        } else {
            let _ = std::fs::remove_file(&desk);
        }
    }
    complete_step(prog, &mut done, total, label);

    let label = "Registering with Windows";
    set_label(prog, label);
    let size_kb = ((bundle.app.len() + bundle.host.len()) / 1024) as u32;
    write_uninstall_entry(scope, &dest, &exe, size_kb);
    if opts.default_viewer {
        register_viewer(scope, &exe);
    }
    complete_step(prog, &mut done, total, label);

    let label = "Applying your choices";
    set_label(prog, label);
    let mut cfg = Config::load();
    cfg.launch_at_startup = opts.startup;
    cfg.close_to_tray = opts.tray;
    cfg.printscreen_capture = opts.printscreen;
    cfg.replace_ctrl_v = opts.ctrl_v;
    cfg.save().map_err(|e| format!("Could not save settings: {}", e))?;
    // Startup is a per-account preference, so it always lives in HKCU even
    // for an all-users install.
    set_run_entry(opts.startup, &exe);
    if opts.printscreen {
        // Turn off Windows' own Print Screen snipping so the key is ours.
        let _ = platform::set_printscreen_for_snipping(false);
    }
    complete_step(prog, &mut done, total, label);

    if scope.is_machine() {
        cleanup_previous_user_copy(&dest);
    }

    if opts.remove_snip {
        let label = "Removing the Windows Snipping Tool";
        set_label(prog, label);
        let _ = platform::remove_appx("Microsoft.ScreenSketch");
        complete_step(prog, &mut done, total, label);
    }
    if opts.remove_photos {
        let label = "Removing the Windows Photos app";
        set_label(prog, label);
        let _ = platform::remove_appx("Microsoft.Windows.Photos");
        complete_step(prog, &mut done, total, label);
    }

    if opts.tray {
        let label = "Starting LastSnap in the background";
        set_label(prog, label);
        launch_app(&exe, "--background");
        complete_step(prog, &mut done, total, label);
    }

    if let Ok(mut p) = prog.lock() {
        p.frac = 1.0;
        p.label = "Finished".to_string();
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Worker: uninstall
// ---------------------------------------------------------------------------

/// Returns `true` when the uninstaller is running from inside the install
/// folder and therefore has to delete itself after the process exits.
fn run_uninstall(
    dest: &Path,
    self_exe: &Path,
    keep_settings: bool,
    scope: Scope,
    prog: &Arc<Mutex<Progress>>,
) -> Result<bool, String> {
    let total = 5.0_f32;
    let mut done = 0.0_f32;

    let label = "Stopping LastSnap";
    set_label(prog, label);
    kill_lastsnap();
    complete_step(prog, &mut done, total, label);

    let label = "Removing shortcuts";
    set_label(prog, label);
    remove_shortcuts(scope);
    if scope.is_machine() && is_elevated() {
        // Clean up any leftover per-account entries too.
        remove_shortcuts(Scope::User);
    }
    complete_step(prog, &mut done, total, label);

    let label = "Restoring Windows settings";
    set_label(prog, label);
    set_run_entry(false, self_exe);
    let _ = platform::set_printscreen_for_snipping(true);
    unregister_viewer(scope);
    delete_reg_tree(scope, UNINSTALL_KEY);
    if scope.is_machine() && is_elevated() {
        unregister_viewer(Scope::User);
        delete_reg_tree(Scope::User, UNINSTALL_KEY);
    }
    complete_step(prog, &mut done, total, label);

    let label = "Removing program files";
    set_label(prog, label);
    let exe = dest.join("LastSnap.exe");
    let uninst = dest.join("Uninstall.exe");
    let _ = remove_with_retry(&exe);
    let _ = std::fs::remove_file(dest.join("LastSnap.exe.new"));
    let _ = std::fs::remove_file(dest.join("Uninstall.exe.new"));
    let _ = std::fs::remove_file(dest.join(SCOPE_FILE));
    if !keep_settings {
        let cfg_dir = Config::dir();
        let _ = std::fs::remove_dir_all(&cfg_dir);
    }
    // Remove the uninstaller immediately when we were launched from somewhere
    // else (for example a fresh download); otherwise it is deleted after exit.
    let running_uninst = same_file(self_exe, &uninst);
    if !running_uninst {
        let _ = remove_with_retry(&uninst);
    }
    complete_step(prog, &mut done, total, label);

    let label = "Finishing up";
    set_label(prog, label);
    if !running_uninst {
        let _ = std::fs::remove_dir(dest);
    }
    complete_step(prog, &mut done, total, label);

    if let Ok(mut p) = prog.lock() {
        p.frac = 1.0;
        p.label = "Removed".to_string();
    }
    Ok(running_uninst)
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x.to_string_lossy().eq_ignore_ascii_case(&y.to_string_lossy()),
        _ => a.to_string_lossy().eq_ignore_ascii_case(&b.to_string_lossy()),
    }
}

// ---------------------------------------------------------------------------
// Silent mode
// ---------------------------------------------------------------------------

fn silent_main(args: &Args) -> i32 {
    let prog = Arc::new(Mutex::new(Progress::default()));
    if args.uninstall {
        let mut scope = args.scope.or_else(installed_scope);
        let fallback = scope.map(|s| s.default_dest()).unwrap_or_else(default_dest);
        let dest = args
            .dir
            .clone()
            .or_else(|| scope.and_then(scope_install_location))
            .or_else(installed_location)
            .unwrap_or(fallback);
        if scope.is_none() {
            scope = read_scope_file(&dest);
        }
        let scope = scope.unwrap_or(Scope::User);
        if scope.is_machine() && !is_elevated() {
            return 4; // Run the uninstaller as administrator.
        }
        let self_exe = std::env::current_exe().unwrap_or_default();
        return match run_uninstall(&dest, &self_exe, args.keep_settings, scope, &prog) {
            Ok(needs_self_delete) => {
                if needs_self_delete {
                    schedule_self_delete(&self_exe, &dest);
                }
                0
            }
            Err(_) => 3,
        };
    }
    let bundle = match load_bundle() {
        Ok(b) => b,
        Err(_) => return 2,
    };
    let scope = args
        .scope
        .unwrap_or(if is_elevated() { Scope::Machine } else { Scope::User });
    if scope.is_machine() && !is_elevated() {
        return 4; // Ask the caller to run setup as administrator.
    }
    let dest = args.dir.clone().unwrap_or_else(|| scope.default_dest());
    let mut opts = InstallOpts::recommended(dest, scope);
    opts.startup = !args.no_startup;
    opts.tray = !args.no_tray;
    opts.desktop = !args.no_desktop;
    opts.printscreen = !args.no_printscreen;
    opts.ctrl_v = args.ctrl_v;
    opts.default_viewer = !args.no_viewer;
    opts.remove_snip = args.remove_snip;
    opts.remove_photos = args.remove_photos;
    match run_install(&bundle, &opts, &prog) {
        Ok(()) => 0,
        Err(_) => 3,
    }
}

// ---------------------------------------------------------------------------
// GUI
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Options,
    Working,
    Finished,
    UninstallOptions,
    UninstallWorking,
    UninstallFinished,
}

struct SetupApp {
    pal: Palette,
    uninstall_mode: bool,
    page: Page,
    bundle: Option<Bundle>,
    load_error: Option<String>,

    // Install / uninstall scope
    scope: Scope,
    existing_scope: Option<Scope>,
    dest: String,
    dest_custom: bool,
    elevation_error: Option<String>,

    // Install options
    opt_startup: bool,
    opt_tray: bool,
    opt_desktop: bool,
    opt_printscreen: bool,
    opt_ctrl_v: bool,
    opt_default_viewer: bool,
    opt_remove_snip: bool,
    opt_remove_photos: bool,
    snip_installed: bool,
    photos_installed: bool,

    // Uninstall options
    installed_version: String,
    keep_settings: bool,

    // Worker state
    prog: Arc<Mutex<Progress>>,
    rx: Option<Receiver<Result<bool, String>>>,
    result: Option<Result<bool, String>>,
    dest_for_action: PathBuf,
    launch_after: bool,
    open_default_apps: bool,
    auto_install: bool,
    auto_uninstall: bool,
}

fn quote_arg(path: &Path) -> String {
    format!("\"{}\"", path.display())
}

fn elevate_install(opts: &InstallOpts) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot locate setup: {}", e))?;
    let mut args = String::from("--elevated-install --machine --dir ");
    args.push_str(&quote_arg(&opts.dest));
    if !opts.startup {
        args.push_str(" --no-startup");
    }
    if !opts.tray {
        args.push_str(" --no-tray");
    }
    if !opts.desktop {
        args.push_str(" --no-desktop");
    }
    if !opts.printscreen {
        args.push_str(" --no-printscreen");
    }
    if opts.ctrl_v {
        args.push_str(" --ctrl-v");
    }
    if !opts.default_viewer {
        args.push_str(" --no-viewer");
    }
    if opts.remove_snip {
        args.push_str(" --remove-snip");
    }
    if opts.remove_photos {
        args.push_str(" --remove-photos");
    }
    shell_execute_runas(&exe, &args)
}

fn elevate_uninstall(dest: &Path, keep_settings: bool) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("Cannot locate the uninstaller: {}", e))?;
    let mut args = String::from("--uninstall --elevated-uninstall --machine --dir ");
    args.push_str(&quote_arg(dest));
    if keep_settings {
        args.push_str(" --keep-settings");
    }
    shell_execute_runas(&exe, &args)
}

impl SetupApp {
    fn new(cc: &eframe::CreationContext<'_>, args: &Args) -> Self {
        let pal = theme::apply_theme(&cc.egui_ctx, ThemeMode::Dark);
        let uninstall_mode = args.uninstall;
        let bundle = if uninstall_mode {
            None
        } else {
            match load_bundle() {
                Ok(b) => Some(b),
                Err(e) => {
                    // Keep the message for the UI below.
                    let _ = &e;
                    None
                }
            }
        };
        let load_error = if uninstall_mode {
            None
        } else if bundle.is_none() {
            Some("This installer has no LastSnap payload attached. Download LastSnap-Setup from the releases page.".to_string())
        } else {
            None
        };

        let existing_scope = installed_scope();
        let mut scope = args.scope.or(existing_scope).unwrap_or(Scope::Machine);

        // When the uninstaller is launched from the install folder, prefer the
        // scope recorded next to the files over the registry.
        let dir_hint = args.dir.clone().or_else(|| scope_install_location(scope));
        if uninstall_mode {
            if let Some(dir) = &dir_hint {
                if let Some(recorded) = read_scope_file(dir) {
                    scope = args.scope.unwrap_or(recorded);
                }
            }
        }

        let dest = args
            .dir
            .clone()
            .or_else(|| scope_install_location(scope))
            .or_else(installed_location)
            .unwrap_or_else(|| scope.default_dest());

        let installed_version = installed_version().unwrap_or_else(|| VERSION.to_string());

        let (snip_installed, photos_installed) = if uninstall_mode {
            (false, false)
        } else {
            (
                platform::appx_installed("Microsoft.ScreenSketch"),
                platform::appx_installed("Microsoft.Windows.Photos"),
            )
        };

        let elevated_install = args.elevated_install && !uninstall_mode;
        let mut opt_startup = true;
        let mut opt_tray = true;
        let mut opt_desktop = true;
        let mut opt_printscreen = true;
        let mut opt_ctrl_v = false;
        let mut opt_default_viewer = true;
        let mut opt_remove_snip = false;
        let mut opt_remove_photos = false;
        if elevated_install {
            opt_startup = !args.no_startup;
            opt_tray = !args.no_tray;
            opt_desktop = !args.no_desktop;
            opt_printscreen = !args.no_printscreen;
            opt_ctrl_v = args.ctrl_v;
            opt_default_viewer = !args.no_viewer;
            opt_remove_snip = args.remove_snip;
            opt_remove_photos = args.remove_photos;
        }

        Self {
            pal,
            uninstall_mode,
            page: if uninstall_mode { Page::UninstallOptions } else { Page::Options },
            bundle,
            load_error,
            scope,
            existing_scope,
            dest: dest.to_string_lossy().to_string(),
            dest_custom: args.dir.is_some(),
            elevation_error: None,
            opt_startup,
            opt_tray,
            opt_desktop,
            opt_printscreen,
            opt_ctrl_v,
            opt_default_viewer,
            opt_remove_snip,
            opt_remove_photos,
            snip_installed,
            photos_installed,
            installed_version,
            keep_settings: args.keep_settings,
            prog: Arc::new(Mutex::new(Progress::default())),
            rx: None,
            result: None,
            dest_for_action: dest,
            launch_after: true,
            open_default_apps: true,
            auto_install: elevated_install,
            auto_uninstall: args.elevated_uninstall && uninstall_mode,
        }
    }

    fn set_scope(&mut self, scope: Scope) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        if !self.dest_custom {
            self.dest = scope.default_dest().to_string_lossy().to_string();
        }
        self.elevation_error = None;
    }

    fn install_opts(&self) -> InstallOpts {
        InstallOpts {
            dest: PathBuf::from(self.dest.trim()),
            scope: self.scope,
            startup: self.opt_startup,
            tray: self.opt_tray,
            desktop: self.opt_desktop,
            printscreen: self.opt_printscreen,
            ctrl_v: self.opt_ctrl_v,
            default_viewer: self.opt_default_viewer,
            remove_snip: self.opt_remove_snip && self.snip_installed,
            remove_photos: self.opt_remove_photos && self.photos_installed,
        }
    }

    fn close(&self, ctx: &Context) {
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }

    fn start_install(&mut self, ctx: &Context) {
        self.auto_install = false;
        let opts = self.install_opts();
        if opts.scope.is_machine() && !is_elevated() {
            match elevate_install(&opts) {
                Ok(()) => self.close(ctx),
                Err(e) => {
                    self.elevation_error = Some(e);
                    ctx.request_repaint();
                }
            }
            return;
        }
        let Some(bundle) = self.bundle.take() else {
            return;
        };
        self.dest_for_action = opts.dest.clone();
        self.prog = Arc::new(Mutex::new(Progress::default()));
        let prog = self.prog.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.result = None;
        self.page = Page::Working;
        std::thread::Builder::new()
            .name("lastsnap-install".into())
            .spawn(move || {
                let _ = tx.send(run_install(&bundle, &opts, &prog).map(|()| false));
            })
            .ok();
        ctx.request_repaint();
    }

    fn start_uninstall(&mut self, ctx: &Context) {
        self.auto_uninstall = false;
        let dest = self.dest_for_action.clone();
        if self.scope.is_machine() && !is_elevated() {
            match elevate_uninstall(&dest, self.keep_settings) {
                Ok(()) => self.close(ctx),
                Err(e) => {
                    self.elevation_error = Some(e);
                    ctx.request_repaint();
                }
            }
            return;
        }
        let keep = self.keep_settings;
        let scope = self.scope;
        self.prog = Arc::new(Mutex::new(Progress::default()));
        let prog = self.prog.clone();
        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.result = None;
        self.page = Page::UninstallWorking;
        std::thread::Builder::new()
            .name("lastsnap-uninstall".into())
            .spawn(move || {
                let self_exe = std::env::current_exe().unwrap_or_default();
                let _ = tx.send(run_uninstall(&dest, &self_exe, keep, scope, &prog));
            })
            .ok();
        ctx.request_repaint();
    }

    fn poll_worker(&mut self, ctx: &Context) {
        let finished = if let Some(rx) = &self.rx {
            match rx.try_recv() {
                Ok(res) => Some(res),
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("The installer stopped unexpectedly.".into())),
            }
        } else {
            None
        };
        if let Some(res) = finished {
            self.rx = None;
            self.result = Some(res);
            self.page = match self.page {
                Page::Working => Page::Finished,
                Page::UninstallWorking => Page::UninstallFinished,
                p => p,
            };
            ctx.request_repaint();
        } else if self.rx.is_some() {
            ctx.request_repaint_after(Duration::from_millis(60));
        }
    }

    // ---- Chrome -------------------------------------------------------------

    fn titlebar(&mut self, ctx: &Context) {
        let pal = self.pal;
        egui::TopBottomPanel::top("titlebar")
            .exact_height(48.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(egui::Margin::symmetric(16, 0)),
            )
            .show(ctx, |ui| {
                let full = ui.max_rect();
                let drag_rect = Rect::from_min_max(full.min, pos2(full.right() - 48.0, full.bottom()));
                let drag = ui.interact(drag_rect, ui.id().with("tb-drag"), Sense::click_and_drag());
                if drag.drag_started() {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
                let logo = Rect::from_min_size(pos2(full.left(), full.center().y - 12.0), vec2(24.0, 24.0));
                paint_logo(ui.painter(), logo, &pal);
                ui.painter().text(
                    pos2(logo.right() + 10.0, full.center().y),
                    Align2::LEFT_CENTER,
                    if self.uninstall_mode { "Uninstall LastSnap" } else { "LastSnap Setup" },
                    semibold(13.5),
                    pal.text,
                );
                ui.painter().text(
                    pos2(full.right() - 50.0, full.center().y),
                    Align2::RIGHT_CENTER,
                    format!("v{}", VERSION),
                    theme::mono(10.5),
                    pal.text_muted,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if theme::icon_button(ui, &pal, Icon::Close, false, 30.0, "Close").clicked() {
                        self.close(ctx);
                    }
                });
            });
    }

    fn footer(
        &mut self,
        ctx: &Context,
        left_hint: &str,
        right: impl FnOnce(&mut Self, &mut Ui),
    ) {
        let pal = self.pal;
        egui::TopBottomPanel::bottom("footer")
            .exact_height(66.0)
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg)
                    .stroke(Stroke::new(1.0_f32, pal.border))
                    .inner_margin(egui::Margin::symmetric(24, 0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.label(RichText::new(left_hint).font(regular(11.5)).color(pal.text_muted));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 10.0;
                        right(self, ui);
                    });
                });
            });
    }

    // ---- Options page -------------------------------------------------------

    fn options_page(&mut self, ctx: &Context) {
        let pal = self.pal;
        egui::CentralPanel::default()
            .frame(
                egui::Frame::NONE
                    .fill(pal.bg)
                    .inner_margin(egui::Margin::symmetric(24, 0)),
            )
            .show(ctx, |ui| {
                ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    ui.add_space(16.0);
                    Self::hero(ui, &pal, "Install LastSnap", "The last screenshot app you'll ever need.  ·  Windows 10 & 11  ·  Native Rust, installs into Windows.");

                    if let Some(err) = self.load_error.clone() {
                        ui.add_space(12.0);
                        let frame = egui::Frame::NONE
                            .fill(pal.inverse_bg)
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::same(16));
                        frame.show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(err).font(semibold(13.0)).color(pal.inverse_text));
                        });
                    }
                    if let Some(err) = self.elevation_error.clone() {
                        ui.add_space(12.0);
                        let frame = egui::Frame::NONE
                            .fill(pal.inverse_bg)
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(egui::Margin::same(16));
                        frame.show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.label(RichText::new(err).font(semibold(13.0)).color(pal.inverse_text));
                        });
                    }

                    ui.add_space(12.0);
                    // ---- Install scope --------------------------------------
                    let scope = self.scope;
                    let mut chosen = scope;
                    card_frame(&pal, 16, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        Self::card_header(
                            ui,
                            &pal,
                            "Install for",
                            "Setup can live in Windows like a built-in feature.",
                        );
                        if scope_row(
                            ui,
                            &pal,
                            "All users on this PC",
                            "Program Files  ·  Start menu, Windows Settings and uninstall for every account",
                            scope == Scope::Machine,
                            "System",
                        ) {
                            chosen = Scope::Machine;
                        }
                        ui.add_space(8.0);
                        if scope_row(
                            ui,
                            &pal,
                            "Just me",
                            "Your Windows account only  ·  installs to AppData  ·  no admin prompt",
                            scope == Scope::User,
                            if self.existing_scope == Some(Scope::User) { "Current" } else { "No admin" },
                        ) {
                            chosen = Scope::User;
                        }
                        if scope == Scope::Machine {
                            ui.add_space(10.0);
                            let line = if is_elevated() {
                                "Administrator permission is ready. LastSnap will be registered in Windows Settings and the Start menu."
                            } else if self.existing_scope == Some(Scope::User) {
                                "Windows will ask for administrator permission once, then replace your current per-user install with the system install."
                            } else {
                                "Windows will ask for administrator permission once. LastSnap Settings, uninstall and image support then appear inside Windows."
                            };
                            info_line(ui, &pal, Icon::Lock, line);
                        } else if self.existing_scope == Some(Scope::Machine) {
                            ui.add_space(10.0);
                            info_line(
                                ui,
                                &pal,
                                Icon::Lock,
                                "LastSnap is already installed for all users. Pick \"All users\" to upgrade it, or uninstall it first.",
                            );
                        }
                    });
                    if chosen != scope {
                        self.set_scope(chosen);
                    }

                    ui.add_space(10.0);
                    // ---- Destination ----------------------------------------
                    card_frame(&pal, 16, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let machine = self.scope.is_machine();
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Install location").font(semibold(13.5)).color(pal.text));
                                ui.add_space(1.0);
                                ui.label(
                                    RichText::new(if machine {
                                        "Stored in Program Files for every Windows account on this PC."
                                    } else {
                                        "Installed only for your Windows account."
                                    })
                                    .font(regular(11.5))
                                    .color(pal.text_secondary),
                                );
                            });
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if machine {
                                    badge(ui, &pal, "System", Some(Icon::Bolt), true);
                                } else {
                                    badge(ui, &pal, "No admin", Some(Icon::Lock), false);
                                }
                            });
                        });
                        ui.add_space(10.0);
                        let field_h = 38.0;
                        let browse_w = 92.0;
                        let field_w = ui.available_width() - browse_w - 8.0;
                        let (rect, _) = ui.allocate_exact_size(vec2(field_w, field_h), Sense::hover());
                        ui.painter().rect_filled(rect, CornerRadius::same(10), pal.panel_soft);
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(10),
                            Stroke::new(1.0_f32, pal.border),
                            StrokeKind::Inside,
                        );
                        let edit_rect = rect.shrink2(vec2(12.0, 8.0));
                        let edit_resp = ui.put(
                            edit_rect,
                            egui::TextEdit::singleline(&mut self.dest)
                                .frame(false)
                                .font(theme::regular(12.5))
                                .text_color(pal.text)
                                .desired_width(edit_rect.width())
                                .margin(egui::Margin::same(0)),
                        );
                        if edit_resp.changed() {
                            self.dest_custom = true;
                        }
                        let browse_pos = pos2(rect.right() + 8.0, rect.top());
                        let browse_rect = Rect::from_min_size(browse_pos, vec2(browse_w, field_h));
                        let resp = ui
                            .interact(browse_rect, ui.id().with("browse"), Sense::click())
                            .on_hover_cursor(CursorIcon::PointingHand);
                        let fill = if resp.is_pointer_button_down_on() {
                            pal.active
                        } else if resp.hovered() {
                            pal.hover
                        } else {
                            pal.panel_soft
                        };
                        ui.painter().rect_filled(browse_rect, CornerRadius::same(10), fill);
                        ui.painter().rect_stroke(
                            browse_rect,
                            CornerRadius::same(10),
                            Stroke::new(1.0_f32, pal.border),
                            StrokeKind::Inside,
                        );
                        theme::draw_centered_label(
                            ui.painter(),
                            browse_rect,
                            "Browse…",
                            semibold(12.5),
                            pal.text,
                            Some(Icon::Folder),
                            14.0,
                            6.0,
                        );
                        if resp.clicked() {
                            let start = PathBuf::from(self.dest.trim());
                            let mut dlg = rfd::FileDialog::new().set_title("Choose where LastSnap is installed");
                            if start.exists() {
                                dlg = dlg.set_directory(&start);
                            }
                            if let Some(dir) = dlg.pick_folder() {
                                self.dest = dir.join("LastSnap").to_string_lossy().to_string();
                                self.dest_custom = true;
                            }
                        }
                    });

                    ui.add_space(10.0);
                    // ---- Shortcuts & startup --------------------------------
                    card_frame(&pal, 16, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        Self::card_header(ui, &pal, "Shortcuts & startup", "LastSnap, LastSnap Settings and Uninstall are added to the Start menu.");
                        Self::option_row(
                            ui, &pal,
                            "Launch at startup",
                            "Start quietly in the background when you sign in, so Ctrl+Shift+S is ready instantly.",
                            &mut self.opt_startup,
                            true,
                            Some("Instant"),
                        );
                        Self::row_divider(ui, &pal);
                        Self::option_row(
                            ui, &pal,
                            "Keep running in the background",
                            "Closing the window keeps LastSnap alive in the tray, like a built-in Windows feature.",
                            &mut self.opt_tray,
                            true,
                            None,
                        );
                        Self::row_divider(ui, &pal);
                        Self::option_row(
                            ui, &pal,
                            "Desktop shortcut",
                            "Put a LastSnap icon on your desktop.",
                            &mut self.opt_desktop,
                            true,
                            None,
                        );
                    });

                    ui.add_space(10.0);
                    // ---- Replace Windows tools ------------------------------
                    card_frame(&pal, 16, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        Self::card_header(
                            ui, &pal,
                            "Replace Windows tools · optional",
                            "Swap the built-in utilities for LastSnap's faster Rust versions.",
                        );
                        Self::option_row(
                            ui, &pal,
                            "Print Screen key",
                            "Make Print Screen open LastSnap and turn off Windows' own screen snip.",
                            &mut self.opt_printscreen,
                            true,
                            Some("Recommended"),
                        );
                        Self::row_divider(ui, &pal);
                        Self::option_row(
                            ui, &pal,
                            "Ctrl+V clipboard palette",
                            "Swap plain paste for LastSnap's fast clipboard palette in every app. Ctrl+Shift+V always opens it too.",
                            &mut self.opt_ctrl_v,
                            true,
                            None,
                        );
                        Self::row_divider(ui, &pal);
                        let snip = self.snip_installed;
                        Self::option_row(
                            ui, &pal,
                            "Remove Windows Snipping Tool",
                            if snip {
                                "Uninstalls Microsoft's Snipping Tool. You can reinstall it from the Microsoft Store anytime."
                            } else {
                                "Not installed on this PC — nothing to remove."
                            },
                            &mut self.opt_remove_snip,
                            snip,
                            None,
                        );
                        Self::row_divider(ui, &pal);
                        Self::option_row(
                            ui, &pal,
                            "Use LastSnap for images",
                            "Adds LastSnap to \"Open with\" and Default apps for PNG, JPG, BMP, WEBP and GIF.",
                            &mut self.opt_default_viewer,
                            true,
                            Some("Replaces Photos"),
                        );
                        Self::row_divider(ui, &pal);
                        let photos = self.photos_installed;
                        Self::option_row(
                            ui, &pal,
                            "Remove Windows Photos",
                            if photos {
                                "Uninstalls the Photos app for this account. Reinstall it from the Microsoft Store anytime."
                            } else {
                                "Not installed on this PC — nothing to remove."
                            },
                            &mut self.opt_remove_photos,
                            photos,
                            None,
                        );
                    });

                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        paint_icon(
                            ui.painter(),
                            Rect::from_min_size(ui.cursor().min, vec2(14.0, 14.0)),
                            Icon::Lock,
                            pal.text_muted,
                            pal.bg,
                        );
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new("Everything stays on your PC. No account, no telemetry, no background uploads.")
                                .font(regular(11.5))
                                .color(pal.text_muted),
                        );
                    });
                    ui.add_space(14.0);
                });
            });

        let scope = self.scope;
        let blocked = self.existing_scope == Some(Scope::Machine) && scope == Scope::User;
        let can_install = self.bundle.is_some() && !self.dest.trim().is_empty() && !blocked;
        let hint = if blocked {
            "Uninstall the all-users copy before installing for one account.".to_string()
        } else if scope.is_machine() && !is_elevated() {
            "Windows will ask for administrator permission once.".to_string()
        } else {
            format!("LastSnap {}  ·  MIT licensed  ·  Built with Rust", VERSION)
        };
        let button_label = if scope.is_machine() {
            "Install for all users"
        } else {
            "Install for me"
        };
        self.footer(ctx, &hint, |app, ui| {
            if button(ui, &pal, button_label, Some(Icon::ArrowRight), ButtonKind::Primary, 190.0, 38.0)
                .on_hover_text(if scope.is_machine() {
                    "Install LastSnap into Program Files for every account on this PC"
                } else {
                    "Install LastSnap for this account only"
                })
                .clicked()
                && can_install
            {
                app.start_install(ui.ctx());
            }
            if button(ui, &pal, "Cancel", None, ButtonKind::Ghost, 78.0, 38.0).clicked() {
                app.close(ui.ctx());
            }
        });
    }

    fn hero(ui: &mut Ui, pal: &Palette, title: &str, subtitle: &str) {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(60.0, 60.0), Sense::hover());
            paint_logo(ui.painter(), rect, pal);
            ui.add_space(10.0);
            ui.vertical(|ui| {
                ui.add_space(2.0);
                ui.label(RichText::new(title).font(theme::bold(27.0)).color(pal.text));
                ui.add_space(1.0);
                ui.label(RichText::new(subtitle).font(regular(12.5)).color(pal.text_secondary));
            });
        });
    }

    fn card_header(ui: &mut Ui, pal: &Palette, title: &str, sub: &str) {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).font(semibold(14.0)).color(pal.text));
                ui.add_space(1.0);
                ui.label(RichText::new(sub).font(regular(11.5)).color(pal.text_secondary));
            });
        });
        ui.add_space(8.0);
    }

    fn row_divider(ui: &mut Ui, pal: &Palette) {
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
        ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0_f32, pal.border));
        ui.add_space(8.0);
    }

    #[allow(clippy::too_many_arguments)]
    fn option_row(
        ui: &mut Ui,
        pal: &Palette,
        title: &str,
        sub: &str,
        value: &mut bool,
        enabled: bool,
        tag: Option<&str>,
    ) -> bool {
        let row_h = 46.0_f32;
        let toggle_w = 46.0_f32;
        ui.horizontal(|ui| {
            let text_w = if tag.is_some() {
                ui.available_width() - toggle_w - 128.0
            } else {
                ui.available_width() - toggle_w - 12.0
            };
            ui.allocate_ui_with_layout(
                vec2(text_w, row_h),
                Layout::top_down(Align::LEFT),
                |ui| {
                    ui.set_width(text_w);
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.label(
                            RichText::new(title)
                                .font(semibold(13.0))
                                .color(if enabled { pal.text } else { pal.text_muted }),
                        );
                    });
                    ui.label(
                        RichText::new(sub)
                            .font(regular(11.5))
                            .color(if enabled { pal.text_secondary } else { pal.text_muted }),
                    );
                },
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let changed = if enabled {
                    toggle(ui, pal, value)
                } else {
                    disabled_toggle(ui, pal);
                    false
                };
                if let Some(t) = tag {
                    badge(ui, pal, t, None, false);
                }
                changed
            })
            .inner
        })
        .inner
    }

    // ---- Progress / done pages ---------------------------------------------

    fn progress_page(&mut self, ctx: &Context, uninstall: bool) {
        let pal = self.pal;
        let prog = self.prog.lock().map(|p| (p.label.clone(), p.frac, p.log.clone())).unwrap_or_default();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::symmetric(40, 0)))
            .show(ctx, |ui| {
                ui.add_space(64.0);
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
                    paint_logo(ui.painter(), rect, &pal);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(if uninstall { "Uninstalling LastSnap" } else { "Installing LastSnap" })
                                .font(theme::bold(24.0))
                                .color(pal.text),
                        );
                        ui.label(
                            RichText::new(format!("{:.0}%", prog.1 * 100.0))
                                .font(theme::mono(13.0))
                                .color(pal.text_secondary),
                        );
                    });
                });
                ui.add_space(22.0);
                // Progress bar
                let (bar, _) = ui.allocate_exact_size(vec2(ui.available_width(), 10.0), Sense::hover());
                ui.painter().rect_filled(bar, CornerRadius::same(5), pal.active);
                let fill_w = (bar.width() * prog.1.clamp(0.0, 1.0)).max(if prog.1 > 0.0 { 10.0 } else { 0.0 });
                if fill_w > 0.0 {
                    let fill = Rect::from_min_size(bar.min, vec2(fill_w.min(bar.width()), bar.height()));
                    ui.painter().rect_filled(fill, CornerRadius::same(5), pal.inverse_bg);
                }
                ui.add_space(14.0);
                ui.label(RichText::new(format!("{}…", prog.0)).font(semibold(14.0)).color(pal.text));
                ui.add_space(18.0);

                card_frame(&pal, 14, 14).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.set_min_height(210.0);
                    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        if prog.2.is_empty() {
                            ui.label(RichText::new("Getting things ready…").font(regular(12.5)).color(pal.text_muted));
                        }
                        for line in &prog.2 {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                                paint_icon(ui.painter(), r, Icon::Check, pal.text, pal.panel);
                                ui.label(RichText::new(line).font(regular(12.5)).color(pal.text_secondary));
                            });
                            ui.add_space(2.0);
                        }
                    });
                });
            });
        self.footer(ctx, "This only takes a few seconds.", |_, _| {});
    }

    fn finished_page(&mut self, ctx: &Context) {
        let pal = self.pal;
        let ok = matches!(self.result, Some(Ok(_)));
        let err_msg = match &self.result {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        let dest = self.dest_for_action.clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::symmetric(40, 0)))
            .show(ctx, |ui| {
                ui.add_space(54.0);
                if ok {
                    let (circle, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
                    ui.painter().circle_filled(circle.center(), 38.0, pal.inverse_bg);
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(circle.center(), vec2(34.0, 34.0)),
                        Icon::Check,
                        pal.inverse_text,
                        pal.inverse_bg,
                    );
                    ui.add_space(18.0);
                    ui.label(RichText::new("LastSnap is ready").font(theme::bold(28.0)).color(pal.text));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(format!(
                            "Version {} is installed for {} in",
                            VERSION,
                            self.scope.label()
                        ))
                        .font(regular(13.5))
                        .color(pal.text_secondary),
                    );
                    ui.label(
                        RichText::new(dest.to_string_lossy().to_string())
                            .font(theme::mono(12.0))
                            .color(pal.text),
                    );
                    ui.add_space(22.0);
                    card_frame(&pal, 16, 16).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let mut rows: Vec<(Icon, String)> = Vec::new();
                        rows.push((
                            Icon::Capture,
                            "Press Ctrl+Shift+S anywhere — or Print Screen — and drag a region.".to_string(),
                        ));
                        rows.push((
                            Icon::Clipboard,
                            if self.opt_ctrl_v {
                                "Ctrl+Shift+V, or plain Ctrl+V, opens the clipboard palette.".to_string()
                            } else {
                                "Ctrl+Shift+V opens the clipboard palette in any app.".to_string()
                            },
                        ));
                        rows.push((
                            Icon::Settings,
                            if self.scope.is_machine() {
                                "Settings live in Windows: Start menu › LastSnap › LastSnap Settings, or Settings › Apps › LastSnap › Modify.".to_string()
                            } else {
                                "Settings are in Start menu › LastSnap › LastSnap Settings, or the tray icon.".to_string()
                            },
                        ));
                        if self.opt_tray {
                            rows.push((
                                Icon::Bolt,
                                "LastSnap is running in the background — close the window any time and it stays ready.".to_string(),
                            ));
                        }
                        if self.opt_startup {
                            rows.push((Icon::Bolt, "LastSnap starts quietly in the background when you sign in to Windows.".to_string()));
                        }
                        if self.opt_default_viewer {
                            rows.push((
                                Icon::Image,
                                "To make LastSnap your default image viewer, pick it under Default apps.".to_string(),
                            ));
                        }
                        for (ic, line) in rows {
                            ui.horizontal(|ui| {
                                let (r, _) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::hover());
                                ui.painter().rect_filled(r, CornerRadius::same(8), pal.panel_soft);
                                paint_icon(
                                    ui.painter(),
                                    Rect::from_center_size(r.center(), vec2(14.0, 14.0)),
                                    ic,
                                    pal.text,
                                    pal.panel_soft,
                                );
                                ui.add_space(4.0);
                                ui.label(RichText::new(line).font(regular(12.5)).color(pal.text_secondary));
                            });
                            ui.add_space(6.0);
                        }
                    });
                    ui.add_space(16.0);
                    let mut launch = self.launch_after;
                    if check_row(ui, &pal, "Open LastSnap now", &mut launch) {
                        self.launch_after = launch;
                    }
                    if self.opt_default_viewer {
                        let mut open_da = self.open_default_apps;
                        if check_row(ui, &pal, "Open Default apps settings to choose LastSnap for images", &mut open_da) {
                            self.open_default_apps = open_da;
                        }
                    }
                } else {
                    let (circle, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
                    ui.painter().circle_filled(circle.center(), 38.0, pal.inverse_bg);
                    paint_icon(
                        ui.painter(),
                        Rect::from_center_size(circle.center(), vec2(32.0, 32.0)),
                        Icon::Close,
                        pal.inverse_text,
                        pal.inverse_bg,
                    );
                    ui.add_space(18.0);
                    ui.label(RichText::new("LastSnap could not be installed").font(theme::bold(26.0)).color(pal.text));
                    ui.add_space(8.0);
                    let msg = err_msg.unwrap_or_else(|| "Something went wrong.".to_string());
                    ui.label(RichText::new(msg).font(regular(13.5)).color(pal.text_secondary));
                }
            });

        let ok2 = matches!(self.result, Some(Ok(_)));
        let opt_default_viewer = self.opt_default_viewer;
        self.footer(ctx, "", |app, ui| {
            if button(
                ui,
                &pal,
                if ok2 { "Finish" } else { "Close" },
                if ok2 { Some(Icon::Check) } else { None },
                ButtonKind::Primary,
                120.0,
                38.0,
            )
            .clicked()
            {
                if ok2 {
                    if app.launch_after {
                        let exe = app.dest_for_action.join("LastSnap.exe");
                        launch_app(&exe, "--view=home");
                    }
                    if app.open_default_apps && opt_default_viewer {
                        let _ = platform::open_uri("ms-settings:defaultapps");
                    }
                }
                app.close(ui.ctx());
            }
        });
    }

    // ---- Uninstall pages ----------------------------------------------------

    fn uninstall_options_page(&mut self, ctx: &Context) {
        let pal = self.pal;
        let dest = self.dest_for_action.clone();
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::symmetric(24, 0)))
            .show(ctx, |ui| {
                ui.add_space(22.0);
                Self::hero(
                    ui,
                    &pal,
                    "Uninstall LastSnap",
                    &format!(
                        "Version {}  ·  installed for {}  ·  {}",
                        self.installed_version,
                        self.scope.label(),
                        dest.display()
                    ),
                );
                if let Some(err) = self.elevation_error.clone() {
                    ui.add_space(12.0);
                    let frame = egui::Frame::NONE
                        .fill(pal.inverse_bg)
                        .corner_radius(CornerRadius::same(14))
                        .inner_margin(egui::Margin::same(16));
                    frame.show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(err).font(semibold(13.0)).color(pal.inverse_text));
                    });
                }
                ui.add_space(16.0);
                card_frame(&pal, 16, 16).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    Self::card_header(ui, &pal, "What will be removed", "Everything below is cleaned up automatically.");
                    for (ic, line) in [
                        (Icon::Folder, "The LastSnap program files, Settings shortcut and uninstaller"),
                        (Icon::Capture, "Start menu entries and the desktop shortcut"),
                        (Icon::Settings, "Windows Settings entry and image viewer registration"),
                        (Icon::Bolt, "Startup entry, Print Screen and Ctrl+V integration"),
                    ] {
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                            paint_icon(ui.painter(), Rect::from_center_size(r.center(), vec2(14.0, 14.0)), ic, pal.text_secondary, pal.panel);
                            ui.add_space(2.0);
                            ui.label(RichText::new(line).font(regular(12.5)).color(pal.text_secondary));
                        });
                        ui.add_space(3.0);
                    }
                    ui.add_space(8.0);
                    Self::row_divider(ui, &pal);
                    let mut keep = self.keep_settings;
                    if check_row(ui, &pal, "Keep my LastSnap settings (theme, OCR languages, save folder)", &mut keep) {
                        self.keep_settings = keep;
                    }
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        paint_icon(ui.painter(), Rect::from_min_size(ui.cursor().min, vec2(14.0, 14.0)), Icon::Image, pal.text_muted, pal.panel);
                        ui.add_space(18.0);
                        ui.label(
                            RichText::new("Your saved screenshots are never deleted.")
                                .font(regular(12.0))
                                .color(pal.text_secondary),
                        );
                    });
                    if self.scope.is_machine() && !is_elevated() {
                        ui.add_space(8.0);
                        info_line(
                            ui,
                            &pal,
                            Icon::Lock,
                            "Windows will ask for administrator permission to remove the all-users install.",
                        );
                    }
                });
            });

        let hint = if self.scope.is_machine() && !is_elevated() {
            "Windows will ask for administrator permission once."
        } else {
            "You can reinstall LastSnap at any time."
        };
        self.footer(ctx, hint, |app, ui| {
            if button(ui, &pal, "Uninstall LastSnap", Some(Icon::Trash), ButtonKind::Primary, 178.0, 38.0).clicked() {
                app.start_uninstall(ui.ctx());
            }
            if button(ui, &pal, "Cancel", None, ButtonKind::Ghost, 78.0, 38.0).clicked() {
                app.close(ui.ctx());
            }
        });
    }

    fn uninstall_finished_page(&mut self, ctx: &Context) {
        let pal = self.pal;
        let ok = matches!(self.result, Some(Ok(_)));
        let needs_self_delete = matches!(self.result, Some(Ok(true)));
        let err_msg = match &self.result {
            Some(Err(e)) => Some(e.clone()),
            _ => None,
        };
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE.fill(pal.bg).inner_margin(egui::Margin::symmetric(40, 0)))
            .show(ctx, |ui| {
                ui.add_space(86.0);
                let (circle, _) = ui.allocate_exact_size(vec2(76.0, 76.0), Sense::hover());
                ui.painter().circle_filled(circle.center(), 38.0, pal.inverse_bg);
                paint_icon(
                    ui.painter(),
                    Rect::from_center_size(circle.center(), vec2(32.0, 32.0)),
                    if ok { Icon::Check } else { Icon::Close },
                    pal.inverse_text,
                    pal.inverse_bg,
                );
                ui.add_space(18.0);
                ui.label(
                    RichText::new(if ok { "LastSnap has been removed" } else { "LastSnap could not be fully removed" })
                        .font(theme::bold(27.0))
                        .color(pal.text),
                );
                ui.add_space(8.0);
                let msg = if ok {
                    "Thanks for trying LastSnap. Your screenshots are still in your Pictures folder.".to_string()
                } else {
                    err_msg.unwrap_or_else(|| "Close any open files and try again.".to_string())
                };
                ui.label(RichText::new(msg).font(regular(13.5)).color(pal.text_secondary));
            });

        self.footer(ctx, "", |app, ui| {
            if button(ui, &pal, "Close", Some(Icon::Check), ButtonKind::Primary, 110.0, 38.0).clicked() {
                if needs_self_delete {
                    if let Ok(exe) = std::env::current_exe() {
                        schedule_self_delete(&exe, &app.dest_for_action);
                    }
                }
                app.close(ui.ctx());
            }
        });
    }
}

fn info_line(ui: &mut Ui, pal: &Palette, icon: Icon, text: &str) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(15.0, 15.0), Sense::hover());
        paint_icon(ui.painter(), r, icon, pal.text_muted, pal.panel);
        ui.add_space(2.0);
        ui.label(
            RichText::new(text)
                .font(regular(11.5))
                .color(pal.text_secondary),
        );
    });
}

/// Radio-style choice row for "Install for all users" / "Just me".
/// Returns true when clicked.
fn scope_row(
    ui: &mut Ui,
    pal: &Palette,
    title: &str,
    subtitle: &str,
    selected: bool,
    badge_text: &str,
) -> bool {
    let width = ui.available_width();
    let h = 62.0_f32;
    let (rect, resp) = ui.allocate_exact_size(vec2(width, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let painter = ui.painter();
    let fill = if selected {
        pal.panel_soft
    } else if hovered {
        pal.hover
    } else {
        pal.panel
    };
    let stroke = if selected || hovered {
        pal.border_strong
    } else {
        pal.border
    };
    painter.rect_filled(rect, CornerRadius::same(12), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(12),
        Stroke::new(1.0_f32, stroke),
        StrokeKind::Inside,
    );

    let center = pos2(rect.left() + 22.0, rect.center().y);
    painter.circle_stroke(
        center,
        8.0,
        Stroke::new(
            1.5_f32,
            if selected { pal.text } else { pal.border_strong },
        ),
    );
    if selected {
        painter.circle_filled(center, 4.2, pal.text);
    }

    let title_gal = painter.layout_no_wrap(title.to_string(), semibold(13.5), pal.text);
    let sub_gal = painter.layout_no_wrap(subtitle.to_string(), regular(11.5), pal.text_secondary);
    painter.galley(
        pos2(rect.left() + 44.0, rect.center().y - title_gal.size().y - 0.5),
        title_gal,
        pal.text,
    );
    painter.galley(
        pos2(rect.left() + 44.0, rect.center().y + 3.0),
        sub_gal,
        pal.text_secondary,
    );

    let badge_gal = painter.layout_no_wrap(badge_text.to_string(), semibold(10.0), pal.text_secondary);
    let bw = badge_gal.size().x + 22.0;
    let br = Rect::from_min_size(
        pos2(rect.right() - bw - 14.0, rect.center().y - 11.0),
        vec2(bw, 22.0),
    );
    painter.rect_filled(br, CornerRadius::same(11), pal.panel_soft);
    painter.rect_stroke(
        br,
        CornerRadius::same(11),
        Stroke::new(1.0_f32, pal.border),
        StrokeKind::Inside,
    );
    painter.galley(
        pos2(br.left() + 11.0, br.center().y - badge_gal.size().y * 0.5),
        badge_gal,
        pal.text_secondary,
    );

    resp.clicked()
}

fn disabled_toggle(ui: &mut Ui, pal: &Palette) {
    let (rect, _) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::hover());
    let track = rect.shrink2(vec2(1.0, 2.0));
    ui.painter().rect_filled(track, CornerRadius::same(11), pal.active);
    ui.painter().circle_filled(pos2(track.left() + 10.5, track.center().y), 8.0, pal.text_muted);
}

/// Hand-drawn checkbox row. Returns true when clicked.
fn check_row(ui: &mut Ui, pal: &Palette, label: &str, value: &mut bool) -> bool {
    let galley = ui.painter().layout_no_wrap(label.to_string(), regular(13.0), pal.text);
    let h = 26.0_f32;
    let w = ui.available_width().min(24.0 + galley.size().x + 12.0);
    let (rect, resp) = ui.allocate_exact_size(vec2(w, h), Sense::click());
    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
    let mut clicked = false;
    if resp.clicked() {
        *value = !*value;
        clicked = true;
    }
    let box_rect = Rect::from_center_size(pos2(rect.left() + 11.0, rect.center().y), vec2(20.0, 20.0));
    let painter = ui.painter();
    if *value {
        painter.rect_filled(box_rect, CornerRadius::same(6), pal.inverse_bg);
        paint_icon(
            painter,
            Rect::from_center_size(box_rect.center(), vec2(13.0, 13.0)),
            Icon::Check,
            pal.inverse_text,
            pal.inverse_bg,
        );
    } else {
        painter.rect_filled(box_rect, CornerRadius::same(6), pal.panel_soft);
        painter.rect_stroke(
            box_rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, if resp.hovered() { pal.border_strong } else { pal.border }),
            StrokeKind::Inside,
        );
    }
    painter.galley(
        pos2(rect.left() + 30.0, rect.center().y - galley.size().y * 0.5),
        galley,
        pal.text,
    );
    clicked
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        self.poll_worker(ctx);
        if self.auto_install && self.page == Page::Options && self.rx.is_none() {
            if self.bundle.is_some() {
                self.start_install(ctx);
            } else {
                self.auto_install = false;
            }
        }
        if self.auto_uninstall && self.page == Page::UninstallOptions && self.rx.is_none() {
            self.start_uninstall(ctx);
        }
        self.titlebar(ctx);
        match self.page {
            Page::Options => self.options_page(ctx),
            Page::Working => self.progress_page(ctx, false),
            Page::Finished => self.finished_page(ctx),
            Page::UninstallOptions => self.uninstall_options_page(ctx),
            Page::UninstallWorking => self.progress_page(ctx, true),
            Page::UninstallFinished => self.uninstall_finished_page(ctx),
        }
    }
}

fn main() -> eframe::Result<()> {
    let args = parse_args();
    if args.silent {
        std::process::exit(silent_main(&args));
    }
    platform::init_dpi();
    platform::hide_console_window();

    let icon = {
        let size = 64u32;
        let rgba = platform::app_icon_rgba(size);
        egui::IconData {
            rgba,
            width: size,
            height: size,
        }
    };
    let title = if args.uninstall { "Uninstall LastSnap" } else { "LastSnap Setup" };
    let viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id("LastSnapSetup")
        .with_inner_size([820.0, 720.0])
        .with_min_inner_size([820.0, 720.0])
        .with_max_inner_size([820.0, 720.0])
        .with_resizable(false)
        .with_decorations(false)
        .with_transparent(false)
        .with_icon(icon);
    let options = eframe::NativeOptions {
        viewport,
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| Ok(Box::new(SetupApp::new(cc, &args)))),
    )
}
