use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

pub const APP_NAME: &str = "Horizon Launcher";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "dark" or "light".
    pub theme: String,
    /// Accent colour as 6 hex digits, no leading '#'.
    pub accent: String,
    pub game_width: u32,
    pub game_height: u32,
    pub fullscreen: bool,
    /// Empty means: use the official launcher folder when it exists.
    pub minecraft_dir: String,
    /// Optional HTTP proxy for every download, e.g. http://127.0.0.1:7890.
    pub proxy: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            accent: "7C5CFF".into(),
            game_width: 1280,
            game_height: 720,
            fullscreen: false,
            minecraft_dir: String::new(),
            proxy: String::new(),
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        if self.theme != "light" {
            self.theme = "dark".into();
        }
        if !is_hex_color(&self.accent) {
            self.accent = "7C5CFF".into();
        }
        self.accent = self.accent.to_ascii_uppercase();
        self.game_width = self.game_width.clamp(640, 7680);
        self.game_height = self.game_height.clamp(480, 4320);
        self.minecraft_dir = self.minecraft_dir.trim().to_string();
        self.proxy = self.proxy.trim().to_string();
        self
    }
}

pub fn is_hex_color(text: &str) -> bool {
    text.len() == 6 && text.chars().all(|c| c.is_ascii_hexdigit())
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Instance {
    pub id: String,
    pub name: String,
    pub group: String,
    pub color: String,
    /// `None` follows the newest installed version; `Some(id)` pins one.
    pub version: Option<String>,
    /// 0 means no launcher-side limit.
    pub memory_mb: u32,
    pub extra_args: String,
    pub created_at: u64,
    pub last_played: u64,
    pub play_seconds: u64,
}

impl Default for Instance {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "Horizon".into(),
            group: "Cá nhân".into(),
            color: "7C5CFF".into(),
            version: None,
            memory_mb: 0,
            extra_args: String::new(),
            created_at: now_unix(),
            last_played: 0,
            play_seconds: 0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerEntry {
    pub id: String,
    pub name: String,
    pub address: String,
    pub note: String,
    pub favorite: bool,
    pub last_played: u64,
}

impl Default for ServerEntry {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            address: String::new(),
            note: String::new(),
            favorite: false,
            last_played: 0,
        }
    }
}

/// Safe account information the UI is allowed to hold. Tokens never enter this struct.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub uuid: String,
    pub name: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub id: String,
    pub label: String,
    pub title: String,
    pub date: String,
    pub tag: String,
    pub repo: String,
    pub asset: String,
    pub size: u64,
    pub notes: String,
    pub published_at: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct VersionMeta {
    pub id: String,
    pub label: String,
    pub tag: String,
    pub repo: String,
    pub asset: String,
    pub sha256: String,
    pub date: String,
    pub commit: String,
    pub installed_at: u64,
    /// Folder of `horizon-client.exe`, relative to the version directory.
    pub game_dir: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug)]
pub struct InstalledVersion {
    pub meta: VersionMeta,
    pub dir: std::path::PathBuf,
    pub game_dir: std::path::PathBuf,
}

impl InstalledVersion {
    pub fn client(&self) -> std::path::PathBuf {
        self.game_dir.join("horizon-client.exe")
    }

    pub fn preparer(&self) -> std::path::PathBuf {
        self.game_dir.join("horizon-prepare.exe")
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CatalogIndex {
    pub schema: u32,
    pub projects: Vec<Project>,
    pub revoked: Vec<Revoked>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub summary: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub source: String,
    pub icon: Option<String>,
    pub key: Option<String>,
    pub downloads: u64,
    pub versions: Vec<ProjectVersion>,
    pub categories: Vec<String>,
    pub tags: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProjectVersion {
    pub version: String,
    pub published: String,
    pub changelog: String,
    pub api: String,
    pub side: String,
    pub game: String,
    pub file: ProjectFile,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProjectFile {
    pub name: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    pub signature: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Revoked {
    pub id: String,
    pub sha256: Option<String>,
    pub reason: String,
    pub date: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Mod,
    ResourcePack,
    Shader,
}

impl ContentKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Mod => "Mod",
            Self::ResourcePack => "Resource pack",
            Self::Shader => "Shader",
        }
    }

    pub fn folder(self) -> &'static str {
        match self {
            Self::Mod => "horizon-mods",
            Self::ResourcePack => "resourcepacks",
            Self::Shader => "shaderpacks",
        }
    }
}

#[derive(Clone, Debug)]
pub struct InstalledContent {
    pub id: String,
    pub file: String,
    pub title: String,
    pub version: Option<String>,
    pub kind: ContentKind,
    pub enabled: bool,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct WorldInfo {
    pub folder: String,
    pub name: String,
    pub version: Option<String>,
    pub modified: u64,
    pub size_bytes: u64,
}

/// What a background job may hand back to the UI.
#[derive(Debug)]
pub enum Outcome {
    DeviceCode {
        task_id: u64,
        user_code: String,
        verification_uri: String,
    },
    Releases(Vec<ReleaseInfo>),
    VersionInstalled {
        version_id: String,
        label: String,
    },
    VersionRemoved {
        version_id: String,
    },
    SignedIn(Account),
    Refreshed(Account),
    SignedOut,
    Prepared {
        version_id: String,
    },
    GameStarted {
        instance_id: String,
        task_id: u64,
        log_path: std::path::PathBuf,
    },
    GameExited {
        instance_id: String,
        code: Option<i32>,
        seconds: u64,
        log_path: std::path::PathBuf,
    },
    CatalogLoaded {
        projects: Vec<Project>,
        revoked: Vec<Revoked>,
        total: usize,
        from_cache: bool,
    },
    ContentInstalled {
        instance_id: String,
        title: String,
        kind: ContentKind,
    },
    WorldBackedUp {
        path: std::path::PathBuf,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_are_sanitized() {
        let s = Settings {
            theme: "neon".into(),
            accent: "zzzzzz".into(),
            game_width: 10,
            game_height: 99999,
            proxy: "  http://127.0.0.1:7890  ".into(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(s.theme, "dark");
        assert_eq!(s.accent, "7C5CFF");
        assert_eq!(s.game_width, 640);
        assert_eq!(s.game_height, 4320);
        assert_eq!(s.proxy, "http://127.0.0.1:7890");
    }

    #[test]
    fn accent_accepts_lowercase_hex() {
        let s = Settings {
            accent: "ff8800".into(),
            ..Default::default()
        }
        .sanitized();
        assert_eq!(s.accent, "FF8800");
    }

    #[test]
    fn hex_color_validation() {
        assert!(is_hex_color("00ffAA"));
        assert!(!is_hex_color("00ffa"));
        assert!(!is_hex_color("#00ffaa"));
    }
}
