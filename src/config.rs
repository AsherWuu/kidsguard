use std::{
    env, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::hotkey::Shortcuts;

pub const DEFAULT_STORAGE_BYTES: usize = 5 * 1024 * 1024;
pub const MIN_STORAGE_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    pub storage_limit_bytes: usize,
    pub shortcuts: Shortcuts,
    pub close_behavior: CloseBehavior,
    #[serde(default)]
    pub start_minimized_to_tray: bool,
    #[serde(default)]
    pub auto_start_on_login: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            storage_limit_bytes: DEFAULT_STORAGE_BYTES,
            shortcuts: Shortcuts::default(),
            close_behavior: CloseBehavior::MinimizeToTray,
            start_minimized_to_tray: false,
            auto_start_on_login: false,
        }
    }
}

impl AppConfig {
    pub fn normalize(&mut self) {
        self.storage_limit_bytes = self.storage_limit_bytes.max(MIN_STORAGE_BYTES);
        self.shortcuts.clipboard_window.normalize();
        self.shortcuts.child_mode.normalize();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CloseBehavior {
    MinimizeToTray,
    ExitApp,
}

impl CloseBehavior {
    pub const ALL: [Self; 2] = [Self::MinimizeToTray, Self::ExitApp];

    pub fn label(self) -> &'static str {
        match self {
            Self::MinimizeToTray => "最小化到托盘",
            Self::ExitApp => "直接退出",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
}

impl ConfigStore {
    pub fn new() -> Self {
        Self {
            path: default_config_path(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn history_path(&self) -> PathBuf {
        self.path.with_file_name("history.json")
    }

    pub fn load(&self) -> AppConfig {
        let Ok(text) = fs::read_to_string(&self.path) else {
            return AppConfig::default();
        };

        match serde_json::from_str::<AppConfig>(&text) {
            Ok(mut config) => {
                config.normalize();
                config
            }
            Err(_) => AppConfig::default(),
        }
    }

    pub fn save(&self, config: &AppConfig) -> io::Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(config)?;
        fs::write(&self.path, text)
    }
}

fn default_config_path() -> PathBuf {
    if cfg!(target_os = "windows")
        && let Ok(appdata) = env::var("APPDATA")
    {
        return PathBuf::from(appdata).join("RustCopy").join("config.json");
    }

    if cfg!(target_os = "macos")
        && let Ok(home) = env::var("HOME")
    {
        return PathBuf::from(home)
            .join("Library")
            .join("Application Support")
            .join("RustCopy")
            .join("config.json");
    }

    if let Ok(xdg_config) = env::var("XDG_CONFIG_HOME") {
        return PathBuf::from(xdg_config)
            .join("rustcopy")
            .join("config.json");
    }

    if let Ok(home) = env::var("HOME") {
        return PathBuf::from(home)
            .join(".config")
            .join("rustcopy")
            .join("config.json");
    }

    PathBuf::from("config.json")
}
