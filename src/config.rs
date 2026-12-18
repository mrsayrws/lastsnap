use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeMode,
    pub launch_at_startup: bool,
    pub close_to_tray: bool,
    pub printscreen_capture: bool,
    pub replace_ctrl_v: bool,
    pub ocr_language: Option<String>,
    pub ocr_auto_copy: bool,
    pub auto_save: bool,
    pub save_dir: String,
    pub history_limit: usize,
    pub image_history_limit: usize,
    pub show_ocr_boxes: bool,
    pub ui_language: String,
    pub first_run: bool,
    pub show_hints: bool,
}

impl Default for Config {
    fn default() -> Self {
        let save_dir = dirs::picture_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LastSnap")
            .to_string_lossy()
            .to_string();

        Self {
            theme: ThemeMode::Dark,
            launch_at_startup: false,
            close_to_tray: true,
            printscreen_capture: true,
            replace_ctrl_v: false,
            ocr_language: None,
            ocr_auto_copy: false,
            auto_save: false,
            save_dir,
            history_limit: 60,
            image_history_limit: 16,
            show_ocr_boxes: false,
            ui_language: "en".to_string(),
            first_run: true,
            show_hints: true,
        }
    }
}

impl Config {
    pub fn dir() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("LastSnap")
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.json")
    }

    pub fn load() -> Self {
        let path = Self::path();
        match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = Self::dir();
        fs::create_dir_all(&dir)?;
        let path = Self::path();
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        // Windows rename is atomic enough when the target is replaced.
        if path.exists() {
            let _ = fs::remove_file(&path);
        }
        fs::rename(tmp, path)?;
        Ok(())
    }

    pub fn save_dir_path(&self) -> PathBuf {
        let p = PathBuf::from(&self.save_dir);
        if p.as_os_str().is_empty() {
            dirs::picture_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join("LastSnap")
        } else {
            p
        }
    }
}
