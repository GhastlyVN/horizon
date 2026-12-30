//! Horizon mod registry: catalog, verified content installs and per-instance content toggles.

use crate::models::{
    CatalogIndex, ContentKind, InstalledContent, Outcome, Project, ProjectVersion, Revoked,
};
use crate::net;
use crate::store;
use crate::tasks::Job;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

pub const CATALOG_URL: &str = "https://horizon-rust.github.io/horizon-mods/index.json";
pub const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MODS_LIST: &str = "horizon-mods.txt";
const GRAPHICS: &str = "horizon-graphics.txt";
const OPTIONS: &str = "options.txt";
const RECORDS: &str = "content.json";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct ContentRecord {
    id: String,
    title: String,
    version: String,
    kind: String,
    sha256: String,
    file: String,
}

pub fn content_kind(kind: &str) -> Option<ContentKind> {
    match kind {
        "mod" => Some(ContentKind::Mod),
        "resourcepack" => Some(ContentKind::ResourcePack),
        "shader" | "shaderpack" => Some(ContentKind::Shader),
        _ => None,
    }
}

pub fn kind_key(kind: ContentKind) -> &'static str {
    match kind {
        ContentKind::Mod => "mod",
        ContentKind::ResourcePack => "resourcepack",
        ContentKind::Shader => "shader",
    }
}

fn parse_catalog(bytes: &[u8]) -> Result<(Vec<Project>, Vec<Revoked>), String> {
    let index: CatalogIndex = serde_json::from_slice(bytes)
        .map_err(|e| format!("Danh mục nội dung không hợp lệ: {e}"))?;
    if index.schema > 1 {
        return Err("Danh mục nội dung dùng định dạng mới hơn; hãy cập nhật launcher.".into());
    }
    let mut projects: Vec<Project> = index
        .projects
        .into_iter()
        .filter(|p| {
            content_kind(&p.kind).is_some() && !p.versions.is_empty() && net::plain_id(&p.id)
        })
        .collect();
    projects.sort_by(|a, b| {
        b.downloads
            .cmp(&a.downloads)
            .then_with(|| a.name.cmp(&b.name))
    });
    Ok((projects, index.revoked))
}

/// Loads the registry index (with an offline cache fallback).
/// Returns (projects, revoked, from_cache).
pub fn load_catalog(
    agent: &ureq::Agent,
    base: &Path,
) -> Result<(Vec<Project>, Vec<Revoked>, bool), String> {
    let cache = store::catalog_cache_path(base);
    match net::fetch_bytes(agent, CATALOG_URL, 32 * 1024 * 1024)
        .and_then(|bytes| parse_catalog(&bytes).map(|parsed| (bytes, parsed)))
    {
        Ok((bytes, (projects, revoked))) => {
            let _ = store::write_atomic(&cache, &bytes);
            Ok((projects, revoked, false))
        }
        Err(error) => {
            let cached = fs::read(&cache)
                .ok()
                .and_then(|bytes| parse_catalog(&bytes).ok())
                .filter(|(list, _)| !list.is_empty());
            match cached {
                Some((projects, revoked)) => Ok((projects, revoked, true)),
                None => Err(error),
            }
        }
    }
}

/// A revocation reason for this project id + file digest, if any.
pub fn revoked_reason(list: &[Revoked], id: &str, sha256: &str) -> Option<String> {
    list.iter()
        .find(|r| {
            if r.id != id {
                return false;
            }
            match r.sha256.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(sha) => sha.eq_ignore_ascii_case(sha256),
                None => true,
            }
        })
        .map(|r| {
            if r.reason.trim().is_empty() {
                "Đã bị thu hồi khỏi danh mục.".to_string()
            } else {
                r.reason.trim().to_owned()
            }
        })
}

pub fn latest_version(project: &Project) -> Option<&ProjectVersion> {
    project.versions.first()
}

fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn records_path(instance_dir: &Path) -> PathBuf {
    instance_dir.join(RECORDS)
}

fn load_records(instance_dir: &Path) -> BTreeMap<String, ContentRecord> {
    fs::read(records_path(instance_dir))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_records(
    instance_dir: &Path,
    records: &BTreeMap<String, ContentRecord>,
) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(records).map_err(|e| e.to_string())?;
    store::write_atomic(&records_path(instance_dir), &bytes)
}

fn record_key(kind: ContentKind, id: &str) -> String {
    format!("{}:{id}", kind_key(kind))
}

/// File names accepted from the registry: strict ASCII, no spaces.
fn registry_file_name_ok(name: &str) -> bool {
    net::plain_file_name(name)
}

/// File names already on disk (possibly user-created) that are still safe to join to a folder.
pub fn safe_local_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name != "."
        && name != ".."
        && !name.starts_with('.')
        && !name.contains("..")
        && !name.contains(['/', '\\', ':', '\0'])
}

fn read_text(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

fn write_lines(path: &Path, lines: &[String]) -> Result<(), String> {
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    store::write_atomic(path, out.as_bytes())
}

// ---------------------------------------------------------------------------
// Mods: horizon-mods.txt

pub fn is_mod_enabled(instance_dir: &Path, id: &str) -> bool {
    let key = format!("mod.{id}");
    read_text(&instance_dir.join(MODS_LIST))
        .lines()
        .filter_map(|line| line.split_once(':'))
        .any(|(k, v)| k.trim() == key && v.trim() == "true")
}

pub fn set_mod_enabled(instance_dir: &Path, id: &str, on: bool) -> Result<(), String> {
    if !net::plain_id(id) {
        return Err("Mã mod không hợp lệ.".into());
    }
    let key = format!("mod.{id}");
    let mut lines: Vec<String> = read_text(&instance_dir.join(MODS_LIST))
        .lines()
        .filter(|line| line.split_once(':').is_none_or(|(k, _)| k.trim() != key))
        .map(str::to_owned)
        .collect();
    if on {
        lines.push(format!("{key}:true"));
    }
    write_lines(&instance_dir.join(MODS_LIST), &lines)
}

// ---------------------------------------------------------------------------
// Shaders: horizon-graphics.txt pickedShaderPack

pub fn picked_shader(instance_dir: &Path) -> Option<String> {
    read_text(&instance_dir.join(GRAPHICS))
        .lines()
        .find_map(|line| {
            line.split_once(':')
                .filter(|(k, _)| k.trim() == "pickedShaderPack")
                .map(|(_, v)| v.trim().to_owned())
        })
        .filter(|v| !v.is_empty())
}

pub fn set_picked_shader(instance_dir: &Path, name: Option<&str>) -> Result<(), String> {
    if let Some(name) = name {
        if !safe_local_name(name) {
            return Err("Tên shader không hợp lệ.".into());
        }
    }
    let mut lines: Vec<String> = read_text(&instance_dir.join(GRAPHICS))
        .lines()
        .filter(|line| {
            line.split_once(':')
                .is_none_or(|(k, _)| k.trim() != "pickedShaderPack")
        })
        .map(str::to_owned)
        .collect();
    lines.push(format!(
        "pickedShaderPack:{}",
        name.unwrap_or_default().trim()
    ));
    write_lines(&instance_dir.join(GRAPHICS), &lines)
}

// ---------------------------------------------------------------------------
// Resource packs: options.txt resourcePacks

pub fn parse_resource_packs(options: &str) -> Vec<String> {
    for line in options.lines() {
        if let Some(rest) = line.trim_start().strip_prefix("resourcePacks:") {
            if let Ok(list) = serde_json::from_str::<Vec<String>>(rest.trim()) {
                return list;
            }
            return Vec::new();
        }
    }
    Vec::new()
}

pub fn with_resource_packs(options: &str, packs: &[String]) -> String {
    let line = format!(
        "resourcePacks:{}",
        serde_json::to_string(packs).unwrap_or_else(|_| "[]".into())
    );
    let mut lines: Vec<String> = options
        .lines()
        .filter(|l| l.trim_start().strip_prefix("resourcePacks:").is_none())
        .map(str::to_owned)
        .collect();
    lines.push(line);
    lines.join("\n") + "\n"
}

pub fn is_resource_pack_enabled(instance_dir: &Path, name: &str) -> bool {
    let key = format!("file/{name}");
    parse_resource_packs(&read_text(&instance_dir.join(OPTIONS)))
        .iter()
        .any(|p| p == &key)
}

pub fn set_resource_pack_enabled(instance_dir: &Path, name: &str, on: bool) -> Result<(), String> {
    if !safe_local_name(name) {
        return Err("Tên resource pack không hợp lệ.".into());
    }
    let path = instance_dir.join(OPTIONS);
    let text = read_text(&path);
    let mut packs = parse_resource_packs(&text);
    let key = format!("file/{name}");
    packs.retain(|p| p != &key && p != name);
    if on {
        packs.push(key);
    }
    store::write_atomic(&path, with_resource_packs(&text, &packs).as_bytes())
}

// ---------------------------------------------------------------------------
// Installed content per instance

fn folder_files(dir: &Path, accept: impl Fn(&str) -> bool) -> Vec<String> {
    let mut files = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !path.is_file() || !safe_local_name(name) || !accept(name) {
            continue;
        }
        files.push(name.to_owned());
    }
    files.sort();
    files
}

fn record_for<'a>(
    records: &'a BTreeMap<String, ContentRecord>,
    kind: ContentKind,
    file: &str,
) -> Option<&'a ContentRecord> {
    records
        .iter()
        .find(|(key, rec)| key.starts_with(&format!("{}:", kind_key(kind))) && rec.file == file)
        .map(|(_, rec)| rec)
}

pub fn installed_content(base: &Path, instance_id: &str) -> Vec<InstalledContent> {
    let dir = store::instance_dir(base, instance_id);
    let records = load_records(&dir);
    let mut out = Vec::new();
    for file in folder_files(&dir.join(ContentKind::Mod.folder()), |n| {
        n.ends_with(".hmod")
    }) {
        let id = file.strip_suffix(".hmod").unwrap_or(&file).to_owned();
        let rec = record_for(&records, ContentKind::Mod, &file);
        let size = fs::metadata(dir.join(ContentKind::Mod.folder()).join(&file))
            .map(|m| m.len())
            .unwrap_or(0);
        out.push(InstalledContent {
            enabled: is_mod_enabled(&dir, &id),
            id,
            title: rec
                .map(|r| r.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| file.clone()),
            version: rec.map(|r| r.version.clone()).filter(|v| !v.is_empty()),
            kind: ContentKind::Mod,
            file,
            size,
        });
    }
    let picked = picked_shader(&dir);
    for file in folder_files(&dir.join(ContentKind::Shader.folder()), |n| {
        n.ends_with(".hshader") || n.ends_with(".zip")
    }) {
        let rec = record_for(&records, ContentKind::Shader, &file);
        let size = fs::metadata(dir.join(ContentKind::Shader.folder()).join(&file))
            .map(|m| m.len())
            .unwrap_or(0);
        out.push(InstalledContent {
            enabled: picked.as_deref() == Some(file.as_str()),
            id: rec.map(|r| r.id.clone()).unwrap_or_default(),
            title: rec
                .map(|r| r.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| file.clone()),
            version: rec.map(|r| r.version.clone()).filter(|v| !v.is_empty()),
            kind: ContentKind::Shader,
            file,
            size,
        });
    }
    for file in folder_files(&dir.join(ContentKind::ResourcePack.folder()), |n| {
        n.ends_with(".zip")
    }) {
        let rec = record_for(&records, ContentKind::ResourcePack, &file);
        let size = fs::metadata(dir.join(ContentKind::ResourcePack.folder()).join(&file))
            .map(|m| m.len())
            .unwrap_or(0);
        out.push(InstalledContent {
            enabled: is_resource_pack_enabled(&dir, &file),
            id: rec.map(|r| r.id.clone()).unwrap_or_default(),
            title: rec
                .map(|r| r.title.clone())
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| file.clone()),
            version: rec.map(|r| r.version.clone()).filter(|v| !v.is_empty()),
            kind: ContentKind::ResourcePack,
            file,
            size,
        });
    }
    out.sort_by(|a, b| {
        a.kind
            .label()
            .cmp(b.kind.label())
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    out
}

pub fn set_enabled(
    base: &Path,
    instance_id: &str,
    entry: &InstalledContent,
    on: bool,
) -> Result<(), String> {
    let dir = store::instance_dir(base, instance_id);
    match entry.kind {
        ContentKind::Mod => set_mod_enabled(&dir, &entry.id, on),
        ContentKind::Shader => {
            if on {
                set_picked_shader(&dir, Some(&entry.file))
            } else if picked_shader(&dir).as_deref() == Some(entry.file.as_str()) {
                set_picked_shader(&dir, None)
            } else {
                Ok(())
            }
        }
        ContentKind::ResourcePack => set_resource_pack_enabled(&dir, &entry.file, on),
    }
}

pub fn remove_content(
    base: &Path,
    instance_id: &str,
    entry: &InstalledContent,
) -> Result<(), String> {
    if !safe_local_name(&entry.file) {
        return Err("Tên tệp không hợp lệ.".into());
    }
    let _ = set_enabled(base, instance_id, entry, false);
    let dir = store::instance_dir(base, instance_id);
    let path = dir.join(entry.kind.folder()).join(&entry.file);
    match fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Không xóa được {}: {e}", entry.file)),
    }
    let mut records = load_records(&dir);
    let before = records.len();
    let kind_key = kind_key(entry.kind);
    records
        .retain(|key, rec| !(key.starts_with(&format!("{kind_key}:")) && rec.file == entry.file));
    if records.len() != before {
        save_records(&dir, &records)?;
    }
    Ok(())
}

/// Turns off installed copies of revoked files and returns one message per copy.
pub fn apply_revocations(base: &Path, instance_id: &str, revoked: &[Revoked]) -> Vec<String> {
    let mut messages = Vec::new();
    if revoked.is_empty() {
        return messages;
    }
    let dir = store::instance_dir(base, instance_id);
    let records = load_records(&dir);
    let entries = installed_content(base, instance_id);
    for entry in entries {
        let Some(rec) = record_for(&records, entry.kind, &entry.file) else {
            continue;
        };
        let Some(reason) = revoked_reason(revoked, &rec.id, &rec.sha256) else {
            continue;
        };
        if set_enabled(base, instance_id, &entry, false).is_ok() {
            messages.push(format!(
                "{} “{}” đã bị tắt: {reason}",
                entry.kind.label(),
                entry.title
            ));
        }
    }
    messages
}

/// Downloads, verifies and installs the newest version of a registry project into an instance.
pub fn install_content(
    job: &Job,
    agent: &ureq::Agent,
    base: &Path,
    instance_id: &str,
    project: &Project,
    revoked: &[Revoked],
) -> Result<Outcome, String> {
    let kind = content_kind(&project.kind)
        .ok_or_else(|| format!("Launcher chưa hỗ trợ loại nội dung “{}”.", project.kind))?;
    if !net::plain_id(&project.id) || project.id.len() > 64 {
        return Err("Mã dự án không hợp lệ.".into());
    }
    let version = latest_version(project).ok_or("Dự án chưa có bản phát hành.")?;
    let file = &version.file;
    let expected = file.sha256.trim().to_ascii_lowercase();
    if !is_sha256_hex(&expected) {
        return Err("Danh mục có SHA-256 không hợp lệ.".into());
    }
    if file.size == 0 || file.size > MAX_FILE_BYTES {
        return Err("Tệp vượt quá giới hạn 64 MiB hoặc thiếu kích thước.".into());
    }
    if !net::allowed_index_url(file.url.trim()) {
        return Err("Đường dẫn tải không phải GitHub Releases hợp lệ.".into());
    }
    if let Some(reason) = revoked_reason(revoked, &project.id, &expected) {
        return Err(format!("Dự án đã bị thu hồi: {reason}"));
    }
    let name = match kind {
        ContentKind::Mod => format!("{}.hmod", project.id),
        _ => file.name.trim().to_owned(),
    };
    if !registry_file_name_ok(&name) {
        return Err("Tên tệp cài đặt không an toàn.".into());
    }
    let key = project
        .key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());
    if key.is_some() && file.signature.as_deref().unwrap_or("").trim().is_empty() {
        return Err("Dự án có khóa ký nhưng bản phát hành thiếu chữ ký minisign.".into());
    }
    let dir = store::instance_dir(base, instance_id);
    let dest_dir = dir.join(kind.folder());
    fs::create_dir_all(&dest_dir).map_err(|e| format!("Không tạo được thư mục nội dung: {e}"))?;
    let dest = dest_dir.join(&name);

    let mut last = String::new();
    job.progress(format!("Đang tải {}...", project.name), Some(0.0));
    net::download_verified(
        agent,
        file.url.trim(),
        &dest,
        MAX_FILE_BYTES,
        &mut |frac| {
            let text = match frac {
                Some(f) => format!("Đang tải {} ({:.0}%)", project.name, f * 100.0),
                None => format!("Đang tải {}...", project.name),
            };
            if text != last {
                last = text.clone();
                job.progress(text, frac);
            }
        },
        &|| job.cancelled(),
        &|path| {
            let meta = fs::metadata(path).map_err(|e| format!("Không đọc được tệp tải về: {e}"))?;
            if meta.len() != file.size {
                return Err(format!(
                    "Kích thước tệp không khớp danh mục ({} ≠ {} byte).",
                    meta.len(),
                    file.size
                ));
            }
            let digest = net::sha256_file(path)?;
            if digest != expected {
                return Err("Tệp tải về sai SHA-256 so với danh mục.".into());
            }
            if let Some(key) = key {
                let signature = file.signature.as_deref().unwrap_or("");
                let data = fs::read(path).map_err(|e| format!("Không đọc được tệp tải về: {e}"))?;
                net::verify_minisign(&data, signature, key)?;
            }
            Ok(())
        },
    )?;

    // Update records and migrate toggles if this replaces a file with a different name.
    let mut records = load_records(&dir);
    let old = records.get(&record_key(kind, &project.id)).cloned();
    if let Some(old) = old {
        if old.file != name && safe_local_name(&old.file) {
            match kind {
                ContentKind::Shader => {
                    if picked_shader(&dir).as_deref() == Some(old.file.as_str()) {
                        let _ = set_picked_shader(&dir, Some(&name));
                    }
                }
                ContentKind::ResourcePack => {
                    if is_resource_pack_enabled(&dir, &old.file) {
                        let _ = set_resource_pack_enabled(&dir, &old.file, false);
                        let _ = set_resource_pack_enabled(&dir, &name, true);
                    }
                }
                ContentKind::Mod => {}
            }
            let _ = fs::remove_file(dest_dir.join(&old.file));
        }
    }
    records.insert(
        record_key(kind, &project.id),
        ContentRecord {
            id: project.id.clone(),
            title: project.name.clone(),
            version: version.version.clone(),
            kind: kind_key(kind).to_owned(),
            sha256: expected.clone(),
            file: name.clone(),
        },
    );
    save_records(&dir, &records)?;
    if kind == ContentKind::Mod {
        // Content mods install switched on; shaders and resource packs stay off until picked.
        let _ = set_mod_enabled(&dir, &project.id, true);
    }
    job.progress(format!("Đã cài {}.", project.name), Some(1.0));
    Ok(Outcome::ContentInstalled {
        instance_id: instance_id.to_owned(),
        title: project.name.clone(),
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ProjectFile;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hlv2-catalog-{tag}-{}-{}",
            std::process::id(),
            crate::models::now_unix()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn content_and_kinds_round_trip() {
        assert_eq!(content_kind("mod"), Some(ContentKind::Mod));
        assert_eq!(
            content_kind("resourcepack"),
            Some(ContentKind::ResourcePack)
        );
        assert_eq!(content_kind("shader"), Some(ContentKind::Shader));
        assert_eq!(content_kind("shaderpack"), Some(ContentKind::Shader));
        assert_eq!(content_kind("native-mod"), None);
        assert_eq!(content_kind("modpack"), None);
        assert_eq!(kind_key(ContentKind::ResourcePack), "resourcepack");
    }

    #[test]
    fn catalog_rejects_newer_schema_and_filters_kinds() {
        let old = br#"{"schema":1,"projects":[
          {"id":"a","kind":"mod","versions":[{"version":"1","file":{"name":"a.hmod"}}]},
          {"id":"b","kind":"native-mod","versions":[{"version":"1","file":{"name":"b.hnmod"}}]},
          {"id":"c","kind":"datapack","versions":[{"version":"1","file":{"name":"c.zip"}}]},
          {"id":"bad/id","kind":"mod","versions":[{"version":"1","file":{"name":"x.hmod"}}]}
        ]}"#;
        let (projects, _) = parse_catalog(old).unwrap();
        assert_eq!(projects.len(), 1);
        assert_eq!(projects[0].id, "a");
        let newer = br#"{"schema":2,"projects":[]}"#;
        assert!(parse_catalog(newer).is_err());
    }

    #[test]
    fn revocations_match_id_and_digest() {
        let revoked = vec![
            Revoked {
                id: "bad".into(),
                sha256: None,
                reason: "Mọi bản".into(),
                date: String::new(),
            },
            Revoked {
                id: "one".into(),
                sha256: Some("aa".repeat(32)),
                reason: "Một bản".into(),
                date: String::new(),
            },
        ];
        assert!(revoked_reason(&revoked, "bad", &"bb".repeat(32)).is_some());
        assert!(revoked_reason(&revoked, "one", &"aa".repeat(32)).is_some());
        assert!(revoked_reason(&revoked, "one", &"bb".repeat(32)).is_none());
        assert!(revoked_reason(&revoked, "fine", &"bb".repeat(32)).is_none());
    }

    #[test]
    fn mods_toggle_through_horizon_mods_txt() {
        let dir = temp_dir("mods");
        assert!(!is_mod_enabled(&dir, "coords_hud"));
        set_mod_enabled(&dir, "coords_hud", true).unwrap();
        set_mod_enabled(&dir, "other_mod", true).unwrap();
        assert!(is_mod_enabled(&dir, "coords_hud"));
        set_mod_enabled(&dir, "coords_hud", false).unwrap();
        assert!(!is_mod_enabled(&dir, "coords_hud"));
        assert!(is_mod_enabled(&dir, "other_mod"));
        assert!(set_mod_enabled(&dir, "Bad/Id", true).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shaders_set_and_clear_picked_pack() {
        let dir = temp_dir("shader");
        fs::write(dir.join(GRAPHICS), "fov:90\n").unwrap();
        set_picked_shader(&dir, Some("glow.hshader")).unwrap();
        assert_eq!(picked_shader(&dir).as_deref(), Some("glow.hshader"));
        set_picked_shader(&dir, None).unwrap();
        assert_eq!(picked_shader(&dir), None);
        assert!(read_text(&dir.join(GRAPHICS)).contains("fov:90"));
        assert!(set_picked_shader(&dir, Some("../x.zip")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn resource_packs_edit_options_line() {
        let options = "fov:0.5\nresourcePacks:[\"vanilla\"]\nlang:vi_vn\n";
        let mut packs = parse_resource_packs(options);
        assert_eq!(packs, vec!["vanilla".to_string()]);
        packs.push("file/cozy.zip".into());
        let out = with_resource_packs(options, &packs);
        assert!(out.contains("fov:0.5"));
        assert!(out.contains("lang:vi_vn"));
        assert!(out.contains("resourcePacks:[\"vanilla\",\"file/cozy.zip\"]"));
        let dir = temp_dir("rp");
        fs::write(dir.join(OPTIONS), &out).unwrap();
        assert!(is_resource_pack_enabled(&dir, "cozy.zip"));
        assert!(!is_resource_pack_enabled(&dir, "other.zip"));
        set_resource_pack_enabled(&dir, "cozy.zip", false).unwrap();
        assert!(!is_resource_pack_enabled(&dir, "cozy.zip"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn installed_scan_and_remove_work_on_temp_instance() {
        let base = temp_dir("installed");
        let dir = store::instance_dir(&base, "default");
        fs::create_dir_all(dir.join("horizon-mods")).unwrap();
        fs::create_dir_all(dir.join("resourcepacks")).unwrap();
        fs::create_dir_all(dir.join("shaderpacks")).unwrap();
        fs::write(dir.join("horizon-mods").join("coords_hud.hmod"), b"x").unwrap();
        fs::write(dir.join("resourcepacks").join("My Pack.zip"), b"x").unwrap();
        fs::write(dir.join("shaderpacks").join("glow.hshader"), b"x").unwrap();
        let mut records = BTreeMap::new();
        records.insert(
            "mod:coords_hud".to_string(),
            ContentRecord {
                id: "coords_hud".into(),
                title: "Coordinates HUD".into(),
                version: "0.1.0".into(),
                kind: "mod".into(),
                sha256: String::new(),
                file: "coords_hud.hmod".into(),
            },
        );
        save_records(&dir, &records).unwrap();
        let list = installed_content(&base, "default");
        assert_eq!(list.len(), 3);
        let csh = list.iter().find(|c| c.kind == ContentKind::Mod).unwrap();
        assert_eq!(csh.title, "Coordinates HUD");
        assert!(!csh.enabled);
        set_enabled(&base, "default", csh, true).unwrap();
        assert!(
            installed_content(&base, "default")
                .iter()
                .any(|c| c.kind == ContentKind::Mod && c.enabled)
        );
        let sh = list.iter().find(|c| c.kind == ContentKind::Shader).unwrap();
        set_enabled(&base, "default", sh, true).unwrap();
        assert_eq!(picked_shader(&dir).as_deref(), Some("glow.hshader"));
        remove_content(&base, "default", sh).unwrap();
        assert!(!dir.join("shaderpacks").join("glow.hshader").exists());
        assert_eq!(picked_shader(&dir), None);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn invalid_project_files_are_rejected_before_network() {
        let base = temp_dir("guard");
        let job = Job {
            id: 1,
            tx: std::sync::mpsc::channel().0,
            cancel: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            ctx: eframe::egui::Context::default(),
            last: std::sync::Mutex::new(std::time::Instant::now()),
        };
        let agent = net::agent("").unwrap();
        let project = Project {
            id: "demo".into(),
            kind: "mod".into(),
            name: "Demo".into(),
            versions: vec![ProjectVersion {
                version: "1.0".into(),
                file: ProjectFile {
                    name: "demo.hmod".into(),
                    url: "https://evil.example/demo.hmod".into(),
                    size: 10,
                    sha256: "aa".repeat(32),
                    signature: None,
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        let err = install_content(&job, &agent, &base, "default", &project, &[]).unwrap_err();
        assert!(err.contains("GitHub Releases"));
        let _ = fs::remove_dir_all(&base);
    }
}
