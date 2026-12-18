pub mod app;
pub mod clipboard;
pub mod config;
pub mod document;
pub mod editor;
pub mod events;
pub mod hook;
pub mod ocr;
pub mod platform;
pub mod text;
pub mod theme;
pub mod tray;
pub mod widgets;

/// Debug-only trace log, written to `%TEMP%\lastsnap-debug.log`. Compiled out
/// of release builds.
pub fn debug_log(line: &str) {
    #[cfg(debug_assertions)]
    {
        use std::io::Write;
        use std::sync::OnceLock;
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        let start = START.get_or_init(std::time::Instant::now);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("lastsnap-debug.log"))
        {
            let _ = writeln!(f, "{:>7}ms {}", start.elapsed().as_millis(), line);
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = line;
    }
}

pub const APP_NAME: &str = "LastSnap";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const WEBSITE: &str = "https://lastsnap-app.github.io/lastsnap/";
pub const GITHUB: &str = "https://github.com/lastsnap-app/lastsnap";
