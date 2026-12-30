use crate::models::{Instance, ServerEntry, Settings};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Root data folder. `HORIZON_LAUNCHER_V2_HOME` overrides it (portable installs and tests).
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("HORIZON_LAUNCHER_V2_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            return PathBuf::from(local).join("HorizonLauncherV2");
        }
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("horizon-launcher-v2");
    }
    PathBuf::from(".horizon-launcher-v2")
}

pub fn versions_dir(base: &Path) -> PathBuf {
    base.join("versions")
}
pub fn instances_dir(base: &Path) -> PathBuf {
    base.join("instances")
}
pub fn instance_dir(base: &Path, id: &str) -> PathBuf {
    instances_dir(base).join(id)
}
pub fn prepared_dir(base: &Path, version_id: &str) -> PathBuf {
    base.join("prepared").join(version_id)
}
pub fn logs_dir(base: &Path) -> PathBuf {
    base.join("logs")
}
pub fn backups_dir(base: &Path) -> PathBuf {
    base.join("backups")
}
pub fn downloads_dir(base: &Path) -> PathBuf {
    base.join("downloads")
}
pub fn cache_dir(base: &Path) -> PathBuf {
    base.join("cache")
}

pub fn ensure_layout(base: &Path) -> Result<(), String> {
    for dir in [
        base.to_path_buf(),
        versions_dir(base),
        instances_dir(base),
        logs_dir(base),
        backups_dir(base),
        downloads_dir(base),
        cache_dir(base),
        base.join("prepared"),
    ] {
        fs::create_dir_all(&dir).map_err(|e| format!("Không tạo được {}: {e}", dir.display()))?;
    }
    Ok(())
}

/// Atomic write: a temp file in the same folder, then rename over the destination.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Không tạo được {}: {e}", parent.display()))?;
    }
    let tmp = path.with_extension(format!(
        "{}.tmp{}",
        path.extension().and_then(|e| e.to_str()).unwrap_or(""),
        std::process::id()
    ));
    {
        let mut file =
            fs::File::create(&tmp).map_err(|e| format!("Không ghi được {}: {e}", tmp.display()))?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|e| format!("Không ghi được {}: {e}", tmp.display()))?;
    }
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("Không lưu được {}: {e}", path.display())
    })
}

pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    write_atomic(path, &bytes)
}

pub fn settings_path(base: &Path) -> PathBuf {
    base.join("settings.json")
}
pub fn instances_path(base: &Path) -> PathBuf {
    base.join("instances.json")
}
pub fn servers_path(base: &Path) -> PathBuf {
    base.join("servers.json")
}
pub fn catalog_cache_path(base: &Path) -> PathBuf {
    base.join("catalog.json")
}

pub fn load_settings(base: &Path) -> Settings {
    load_json::<Settings>(&settings_path(base)).sanitized()
}

pub fn save_settings(base: &Path, settings: &Settings) -> Result<(), String> {
    save_json(&settings_path(base), settings)
}

/// Loads instances, guaranteeing the default instance exists.
pub fn load_instances(base: &Path) -> Vec<Instance> {
    let mut list = load_json::<Vec<Instance>>(&instances_path(base));
    if !list.iter().any(|i| i.id == "default") {
        let created_at = list
            .iter()
            .map(|i| i.created_at)
            .min()
            .unwrap_or_else(crate::models::now_unix);
        list.insert(
            0,
            Instance {
                created_at,
                ..Default::default()
            },
        );
    }
    list
}

pub fn save_instances(base: &Path, list: &[Instance]) -> Result<(), String> {
    save_json(&instances_path(base), &list.to_vec())
}

pub fn load_servers(base: &Path) -> Vec<ServerEntry> {
    load_json(&servers_path(base))
}

pub fn save_servers(base: &Path, list: &[ServerEntry]) -> Result<(), String> {
    save_json(&servers_path(base), &list.to_vec())
}

/// The data directory the original launcher uses, never this launcher's own.
pub fn default_minecraft_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    let candidate = std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join(".minecraft"));
    #[cfg(not(windows))]
    let candidate = std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".minecraft"));
    candidate.filter(|p| p.is_dir())
}

pub fn resolve_minecraft_dir(configured: &str) -> Option<PathBuf> {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        return p.is_dir().then_some(p);
    }
    default_minecraft_dir()
}

pub fn dir_size(path: &Path) -> u64 {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return 0;
    };
    if meta.file_type().is_symlink() {
        return 0;
    }
    if meta.is_file() {
        return meta.len();
    }
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|e| dir_size(&e.path()))
        .fold(0u64, u64::saturating_add)
}

/// Recursively copies a folder, skipping names listed in `skip` at any depth.
pub fn copy_dir(src: &Path, dst: &Path, skip: &[&str]) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("Không tạo được {}: {e}", dst.display()))?;
    let entries =
        fs::read_dir(src).map_err(|e| format!("Không đọc được {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if skip.contains(&name_str.as_ref()) {
            continue;
        }
        let from = entry.path();
        let to = dst.join(&name);
        let meta = fs::symlink_metadata(&from).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            continue;
        }
        if meta.is_dir() {
            copy_dir(&from, &to, skip)?;
        } else {
            fs::copy(&from, &to)
                .map_err(|e| format!("Không sao chép được {}: {e}", from.display()))?;
        }
    }
    Ok(())
}

/// Opens a folder in the system file manager. Errors are ignored on purpose.
pub fn open_folder(path: &Path) {
    if !path.exists() {
        let _ = fs::create_dir_all(path);
    }
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(path).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(path).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hlv2-test-{tag}-{}-{}",
            std::process::id(),
            crate::models::now_unix()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn atomic_json_round_trip() {
        let base = temp_base("roundtrip");
        let settings = Settings {
            accent: "22CC88".into(),
            game_width: 1600,
            ..Default::default()
        };
        save_settings(&base, &settings).unwrap();
        let loaded = load_settings(&base);
        assert_eq!(loaded.accent, "22CC88");
        assert_eq!(loaded.game_width, 1600);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn instances_always_include_default() {
        let base = temp_base("instances");
        let list = load_instances(&base);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].id, "default");
        let mut list = list;
        list.push(Instance {
            id: "abc".into(),
            name: "ABC".into(),
            ..Default::default()
        });
        save_instances(&base, &list).unwrap();
        assert_eq!(load_instances(&base).len(), 2);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn copy_dir_skips_named_folders() {
        let base = temp_base("copy");
        let src = base.join("src");
        fs::create_dir_all(src.join("logs")).unwrap();
        fs::create_dir_all(src.join("saves")).unwrap();
        fs::write(src.join("options.txt"), "a:1").unwrap();
        fs::write(src.join("logs").join("x.log"), "no").unwrap();
        fs::write(src.join("saves").join("w.dat"), "yes").unwrap();
        let dst = base.join("dst");
        copy_dir(&src, &dst, &["logs"]).unwrap();
        assert!(dst.join("options.txt").is_file());
        assert!(dst.join("saves").join("w.dat").is_file());
        assert!(!dst.join("logs").exists());
        let _ = fs::remove_dir_all(&base);
    }
}
