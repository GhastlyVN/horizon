//! Horizon Nightly releases: listing, signed download verification, install and removal.

use crate::models::{InstalledVersion, ReleaseInfo, VersionMeta, now_unix};
use crate::net;
use crate::store;
use crate::tasks::Job;
use crate::util;
use serde_json::Value;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

pub const REPO: &str = "GhastlyVN/horizon";
pub const ASSET: &str = "horizon-windows-x64.zip";
pub const ROLLING_TAG: &str = "elyby-nightly";
pub const MAX_ARCHIVE_BYTES: u64 = 300 * 1024 * 1024;
pub const MAX_EXTRACTED_BYTES: u64 = 1_600 * 1024 * 1024;

/// Version folder id for a release tag: the rolling tag becomes `nightly`.
pub fn version_id_for_tag(tag: &str) -> Result<String, String> {
    let trimmed = tag.trim();
    if trimmed == ROLLING_TAG {
        return Ok("nightly".into());
    }
    if !trimmed.starts_with("elyby-nightly-") || !net::plain_id(trimmed) || trimmed.len() > 80 {
        return Err(format!("Tag phát hành không hợp lệ: {tag}"));
    }
    Ok(trimmed.to_owned())
}

/// Display label for a tag, e.g. `Nightly 2026-12-29 · fbf1ec3`.
pub fn label_for_tag(tag: &str, _published: &str) -> String {
    if tag == ROLLING_TAG {
        return "Nightly mới nhất".into();
    }
    let rest = tag.strip_prefix("elyby-nightly-").unwrap_or(tag);
    match rest.rsplit_once('-') {
        Some((date, commit)) if !date.is_empty() && !commit.is_empty() => {
            format!("Nightly {date} · {}", util::short(commit, 8))
        }
        _ => format!("Nightly {rest}"),
    }
}

/// Short commit from a dated Nightly tag, when the tag carries one.
pub fn commit_from_tag(tag: &str) -> String {
    let rest = tag.strip_prefix("elyby-nightly-").unwrap_or("");
    let tail = rest.rsplit('-').next().unwrap_or("");
    if tail.len() >= 7 && tail.bytes().all(|b| b.is_ascii_hexdigit()) {
        tail.to_owned()
    } else {
        String::new()
    }
}

fn api_releases_url() -> String {
    format!("https://api.github.com/repos/{REPO}/releases?per_page=30")
}

fn parse_releases(bytes: &[u8]) -> Result<Vec<ReleaseInfo>, String> {
    let value: Value = serde_json::from_slice(bytes)
        .map_err(|e| format!("Dữ liệu phát hành không hợp lệ: {e}"))?;
    let list = value
        .as_array()
        .ok_or("GitHub không trả danh sách phát hành.")?;
    let mut out = Vec::new();
    for item in list {
        let Some(tag) = item.get("tag_name").and_then(Value::as_str) else {
            continue;
        };
        if !tag.starts_with("elyby-nightly") {
            continue;
        }
        let published_at = item
            .get("published_at")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let date = published_at.chars().take(10).collect::<String>();
        let title = item
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| {
                item.get("body")
                    .and_then(Value::as_str)
                    .and_then(|body| body.lines().next())
                    .map(|line| line.trim().to_owned())
                    .filter(|s| !s.is_empty())
            })
            .unwrap_or_else(|| label_for_tag(tag, &date));
        let asset = item
            .get("assets")
            .and_then(Value::as_array)
            .and_then(|assets| {
                assets
                    .iter()
                    .find(|a| a.get("name").and_then(Value::as_str) == Some(ASSET))
            });
        let Some(asset) = asset else {
            continue;
        };
        let size = asset.get("size").and_then(Value::as_u64).unwrap_or(0);
        let notes = item
            .get("body")
            .and_then(Value::as_str)
            .map(|body| util::short(body.trim(), 400))
            .unwrap_or_default();
        out.push(ReleaseInfo {
            id: version_id_for_tag(tag).unwrap_or_else(|_| tag.to_owned()),
            label: label_for_tag(tag, &date),
            title,
            date,
            tag: tag.to_owned(),
            repo: REPO.to_owned(),
            asset: ASSET.to_owned(),
            size,
            notes,
            published_at,
        });
    }
    Ok(out)
}

/// Lists Nightly releases; falls back to the last cached list when offline.
pub fn list_releases(agent: &ureq::Agent, base: &Path) -> Result<(Vec<ReleaseInfo>, bool), String> {
    let cache = store::cache_dir(base).join("releases.json");
    match net::fetch_bytes(agent, &api_releases_url(), 4 * 1024 * 1024)
        .and_then(|bytes| parse_releases(&bytes))
    {
        Ok(list) => {
            if let Ok(bytes) = serde_json::to_vec_pretty(&list) {
                let _ = store::write_atomic(&cache, &bytes);
            }
            Ok((list, false))
        }
        Err(error) => {
            let cached: Vec<ReleaseInfo> = fs::read(&cache)
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            if cached.is_empty() {
                Err(error)
            } else {
                Ok((cached, true))
            }
        }
    }
}

fn meta_from_release(release: &ReleaseInfo, digest: &str, size_bytes: u64) -> VersionMeta {
    VersionMeta {
        id: release.id.clone(),
        label: release.label.clone(),
        tag: release.tag.clone(),
        repo: release.repo.clone(),
        asset: release.asset.clone(),
        sha256: digest.to_owned(),
        date: release.date.clone(),
        commit: commit_from_tag(&release.tag),
        installed_at: now_unix(),
        game_dir: "horizon-windows-x64".into(),
        size_bytes,
    }
}

fn release_url(tag: &str, file: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{file}")
}

/// Reads the signed `SHA256SUMS` of a release and returns the digest pinned for the Windows zip.
pub fn signed_digest(
    agent: &ureq::Agent,
    tag: &str,
    cancel: &dyn Fn() -> bool,
) -> Result<String, String> {
    if cancel() {
        return Err(net::CANCELLED.into());
    }
    // The release signature covers the `elyby-nightly-...` release tags by their own name.
    let sums_url = release_url(tag, "SHA256SUMS");
    let sig_url = release_url(tag, "SHA256SUMS.sig");
    let sums = match net::fetch_bytes(agent, &sums_url, 64 * 1024) {
        Ok(sums) => sums,
        Err(_) if tag == ROLLING_TAG => {
            // Rolling releases must exist; a missing signature file is a hard failure below.
            return Err("Không tải được SHA256SUMS của Nightly.".into());
        }
        Err(e) => return Err(e),
    };
    let sig = net::fetch_bytes(agent, &sig_url, 16 * 1024)
        .map_err(|_| "Không tải được chữ ký SHA256SUMS.sig của Nightly.".to_string())?;
    let sig_text = std::str::from_utf8(&sig).map_err(|_| "Chữ ký SHA256SUMS không phải UTF-8.")?;
    net::signed_checksum(tag, &sums, sig_text, ASSET, &net::RELEASE_KEYS)
}

fn unzip_to(zip_path: &Path, dest: &Path) -> Result<(), String> {
    let file = File::open(zip_path).map_err(|e| format!("Không mở được tệp zip: {e}"))?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Tệp zip hỏng: {e}"))?;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Không đọc được mục zip: {e}"))?;
        let rel = entry
            .enclosed_name()
            .ok_or("Tệp zip chứa đường dẫn không an toàn.")?;
        if entry.is_dir() {
            fs::create_dir_all(dest.join(&rel))
                .map_err(|e| format!("Không tạo được thư mục: {e}"))?;
            continue;
        }
        total = total.saturating_add(entry.size());
        if total > MAX_EXTRACTED_BYTES {
            return Err("Tệp zip giải nén ra quá lớn.".into());
        }
        let out_path = dest.join(&rel);
        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Không tạo được thư mục: {e}"))?;
        }
        let mut out = File::create(&out_path).map_err(|e| format!("Không ghi được tệp: {e}"))?;
        io::copy(&mut entry, &mut out).map_err(|e| format!("Không giải nén được: {e}"))?;
    }
    Ok(())
}

fn find_client_dir(extracted: &Path) -> Option<PathBuf> {
    let nested = extracted.join("horizon-windows-x64");
    if nested.join("horizon-client.exe").is_file() {
        return Some(nested);
    }
    if extracted.join("horizon-client.exe").is_file() {
        return Some(extracted.to_path_buf());
    }
    None
}

fn existing_by_digest(base: &Path, digest: &str) -> Option<InstalledVersion> {
    installed_versions(base)
        .into_iter()
        .find(|v| v.meta.sha256.eq_ignore_ascii_case(digest))
}

/// Downloads and installs a Nightly tag. Re-running with the same build is a no-op.
pub fn install_tag(
    job: &Job,
    agent: &ureq::Agent,
    base: &Path,
    tag: &str,
    label: &str,
) -> Result<VersionMeta, String> {
    let id = version_id_for_tag(tag)?;
    if let Some(meta) = installed_meta(base, &id) {
        job.progress(format!("Đã có sẵn {}", meta.label), Some(1.0));
        return Ok(meta);
    }
    job.progress("Đang xác minh chữ ký bản phát hành...", None);
    let digest = signed_digest(agent, tag, &|| job.cancelled())?;
    if let Some(existing) = existing_by_digest(base, &digest) {
        job.progress(
            format!("Bản này đã cài sẵn ({}).", existing.meta.label),
            Some(1.0),
        );
        return Ok(existing.meta);
    }
    let date = String::new();
    let release = ReleaseInfo {
        id: id.clone(),
        label: if label.trim().is_empty() {
            label_for_tag(tag, "")
        } else {
            label.trim().to_owned()
        },
        title: String::new(),
        date: date.clone(),
        tag: tag.to_owned(),
        repo: REPO.to_owned(),
        asset: ASSET.to_owned(),
        size: 0,
        notes: String::new(),
        published_at: String::new(),
    };
    let sums_digest = digest.clone();
    let versions_root = store::versions_dir(base);
    fs::create_dir_all(&versions_root)
        .map_err(|e| format!("Không tạo được thư mục phiên bản: {e}"))?;
    let download_dir = store::downloads_dir(base);
    fs::create_dir_all(&download_dir).map_err(|e| format!("Không tạo được thư mục tải về: {e}"))?;
    let zip_path = download_dir.join(format!("{id}-{}.zip", &digest[..16]));
    let url = release_url(tag, ASSET);
    let mut last_text = String::new();
    let mut last_frac: Option<f32> = None;
    net::download_verified(
        agent,
        &url,
        &zip_path,
        MAX_ARCHIVE_BYTES,
        &mut |frac| {
            let text = match frac {
                Some(f) => format!("Đang tải {} ({:.0}%)", release.label, f * 100.0),
                None => format!("Đang tải {}...", release.label),
            };
            if text != last_text || frac != last_frac {
                last_text = text.clone();
                last_frac = frac;
                job.progress(text, frac);
            }
        },
        &|| job.cancelled(),
        &|path| {
            let meta = fs::metadata(path).map_err(|e| format!("Không đọc được tệp tải về: {e}"))?;
            if meta.len() > MAX_ARCHIVE_BYTES {
                return Err("Tệp tải về lớn hơn giới hạn.".into());
            }
            let got = net::sha256_file(path)?;
            if !got.eq_ignore_ascii_case(&sums_digest) {
                return Err("Tệp tải về không khớp SHA-256 đã ký.".into());
            }
            Ok(())
        },
    )?;
    job.progress("Đang giải nén Horizon Nightly...", Some(1.0));
    let staging = versions_root.join(format!(".staging-{id}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&staging);
    let unpack = staging.join("unpack");
    fs::create_dir_all(&unpack).map_err(|e| format!("Không tạo được thư mục tạm: {e}"))?;
    if let Err(error) = unzip_to(&zip_path, &unpack) {
        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_file(&zip_path);
        return Err(error);
    }
    let Some(game_dir) = find_client_dir(&unpack) else {
        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_file(&zip_path);
        return Err("Bản tải về thiếu horizon-client.exe.".into());
    };
    let rel_dir = game_dir
        .strip_prefix(&unpack)
        .map(|p| p.to_string_lossy().replace('\\', "/"))
        .unwrap_or_else(|_| "horizon-windows-x64".into());
    let mut meta = meta_from_release(
        &release,
        &digest,
        fs::metadata(&zip_path).map(|m| m.len()).unwrap_or(0),
    );
    meta.game_dir = rel_dir;
    meta.date = meta.date.trim().to_owned();
    let meta_bytes = serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?;
    fs::write(unpack.join("meta.json"), meta_bytes)
        .map_err(|e| format!("Không ghi được metadata: {e}"))?;
    fs::write(unpack.join(".complete"), b"")
        .map_err(|e| format!("Không ghi được dấu hoàn tất: {e}"))?;
    let final_dir = store::versions_dir(base).join(&id);
    if final_dir.exists() {
        fs::remove_dir_all(&final_dir).map_err(|e| {
            let _ = fs::remove_dir_all(&staging);
            format!("Không thay được phiên bản cũ (game đang chạy?): {e}")
        })?;
    }
    fs::rename(&unpack, &final_dir).map_err(|e| {
        let _ = fs::remove_dir_all(&staging);
        format!("Không lưu được phiên bản: {e}")
    })?;
    let _ = fs::remove_dir_all(&staging);
    let _ = fs::remove_file(&zip_path);
    job.progress(format!("Đã cài {}.", meta.label), Some(1.0));
    Ok(meta)
}

pub fn installed_meta(base: &Path, id: &str) -> Option<VersionMeta> {
    if !net::plain_id(id) {
        return None;
    }
    let dir = store::versions_dir(base).join(id);
    if !dir.join(".complete").is_file() {
        return None;
    }
    let mut meta: VersionMeta = fs::read(dir.join("meta.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())?;
    meta.id = id.to_owned();
    let game_dir = dir.join(&meta.game_dir);
    if !game_dir.join("horizon-client.exe").is_file() {
        return None;
    }
    Some(meta)
}

pub fn installed_versions(base: &Path) -> Vec<InstalledVersion> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(store::versions_dir(base)) else {
        return found;
    };
    for entry in entries.flatten() {
        let Some(id) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(meta) = installed_meta(base, &id) else {
            continue;
        };
        let dir = entry.path();
        let game_dir = dir.join(&meta.game_dir);
        found.push(InstalledVersion {
            meta,
            dir,
            game_dir,
        });
    }
    found.sort_by(|a, b| {
        b.meta
            .installed_at
            .cmp(&a.meta.installed_at)
            .then_with(|| a.meta.id.cmp(&b.meta.id))
    });
    found
}

pub fn find_installed(base: &Path, id: &str) -> Option<InstalledVersion> {
    let meta = installed_meta(base, id)?;
    let dir = store::versions_dir(base).join(id);
    let game_dir = dir.join(&meta.game_dir);
    Some(InstalledVersion {
        meta,
        dir,
        game_dir,
    })
}

pub fn remove_version(base: &Path, id: &str) -> Result<(), String> {
    if !net::plain_id(id) {
        return Err("Mã phiên bản không hợp lệ.".into());
    }
    let dir = store::versions_dir(base).join(id);
    if !dir.is_dir() {
        return Err(format!("Không có phiên bản {id}."));
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("Không xóa được phiên bản (game đang chạy?): {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_map_to_safe_version_ids() {
        assert_eq!(version_id_for_tag("elyby-nightly").unwrap(), "nightly");
        assert_eq!(
            version_id_for_tag("elyby-nightly-2026-12-29-fbf1ec3").unwrap(),
            "elyby-nightly-2026-12-29-fbf1ec3"
        );
        assert!(version_id_for_tag("other").is_err());
        assert!(version_id_for_tag("elyby-nightly-../../x").is_err());
        assert!(version_id_for_tag("elyby-nightly-ABC").is_err());
    }

    #[test]
    fn labels_and_commits_come_from_the_tag() {
        assert_eq!(
            label_for_tag("elyby-nightly", "2026-12-29"),
            "Nightly mới nhất"
        );
        assert_eq!(
            label_for_tag("elyby-nightly-2026-12-29-fbf1ec3", "2026-12-29"),
            "Nightly 2026-12-29 · fbf1ec3"
        );
        assert_eq!(
            commit_from_tag("elyby-nightly-2026-12-29-fbf1ec3"),
            "fbf1ec3"
        );
        assert_eq!(commit_from_tag("elyby-nightly"), "");
    }

    #[test]
    fn parses_github_release_list() {
        let sample = r#"[
          {"tag_name":"launcher@0.2.200","name":"Launcher","assets":[]},
          {"tag_name":"elyby-nightly","name":"Nightly 2026-12-29 · fbf1ec3","published_at":"2026-12-29T20:59:59Z","body":"Nightly","assets":[{"name":"horizon-windows-x64.zip","size":101269622}]},
          {"tag_name":"elyby-nightly-2026-12-28-abc1234","name":"","published_at":"2026-12-28T10:00:00Z","body":"Bản 28","assets":[{"name":"horizon-windows-x64.zip","size":1000}]}
        ]"#;
        let list = parse_releases(sample.as_bytes()).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "nightly");
        assert_eq!(list[0].tag, "elyby-nightly");
        assert_eq!(list[0].date, "2026-12-29");
        assert_eq!(list[0].size, 101269622);
        assert_eq!(list[1].label, "Nightly 2026-12-28 · abc1234");
        assert_eq!(list[1].title, "Bản 28");
    }
}
