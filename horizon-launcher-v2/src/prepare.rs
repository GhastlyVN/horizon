//! Downloads the pinned Minecraft server jar and runs `horizon-prepare` once per version.

use crate::models::InstalledVersion;
use crate::net;
use crate::tasks::Job;
use crate::util;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};

const MANIFEST_URL: &str = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json";
const MAX_SERVER_JAR: u64 = 200 * 1024 * 1024;

/// The Minecraft version Horizon is prepared for: `research-lock.json` first, then `PLAY.txt`.
/// Returns (version, optional pinned server sha1).
pub fn game_version_in(game_dir: &Path) -> Result<(String, String), String> {
    if let Ok(text) = fs::read_to_string(game_dir.join("research-lock.json")) {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let mc = &value["minecraft"];
            if let Some(version) = mc.get("version").and_then(Value::as_str) {
                if valid_game_version(version) {
                    let sha1 = mc
                        .get("server_sha1")
                        .and_then(Value::as_str)
                        .filter(|s| is_sha1(s))
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    return Ok((version.to_owned(), sha1));
                }
            }
        }
    }
    let play = fs::read_to_string(game_dir.join("PLAY.txt"))
        .map_err(|e| format!("Không đọc được PLAY.txt của bản Horizon: {e}"))?;
    let version = play
        .split("Java Edition ")
        .nth(1)
        .and_then(|s| s.split([',', ' ', '\n', '\r']).next())
        .unwrap_or("")
        .trim();
    if !valid_game_version(version) {
        return Err("Không xác định được phiên bản Minecraft mà bản Horizon này cần.".into());
    }
    Ok((version.to_owned(), String::new()))
}

pub fn valid_game_version(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 40
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
}

fn is_sha1(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_sha256(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

fn non_empty<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[cfg(windows)]
fn hide_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_console(_command: &mut Command) {}

fn run_tool(
    program: &Path,
    args: &[&str],
    cwd: &Path,
    minecraft: Option<&Path>,
) -> Result<(), String> {
    let mut command = Command::new(program);
    command.args(args).current_dir(cwd);
    if let Some(dir) = minecraft {
        command.arg("--minecraft-dir").arg(dir);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    hide_console(&mut command);
    let output = command
        .output()
        .map_err(|e| format!("Không chạy được {}: {e}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if !stderr.trim().is_empty() {
        stderr
    } else {
        stdout
    };
    Err(format!(
        "{} thất bại ({}): {}",
        program
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        output.status,
        util::short(detail.trim(), 400)
    ))
}

/// Prepares resources for an installed version. Skips work when the version is already prepared.
pub fn prepare_version(
    job: &Job,
    agent: &ureq::Agent,
    version: &InstalledVersion,
    minecraft_dir: Option<&Path>,
) -> Result<(), String> {
    let game_dir = &version.game_dir;
    if game_dir.join(".prepared").is_file() && game_dir.join("resources").is_dir() {
        return Ok(());
    }
    if job.cancelled() {
        return Err(net::CANCELLED.into());
    }
    let (mc_version, lock_sha1) = game_version_in(game_dir)?;
    job.progress(
        format!("Đang tìm Minecraft {mc_version} trên Mojang..."),
        None,
    );
    let manifest: Value = net::fetch_json(agent, MANIFEST_URL, 8 * 1024 * 1024)?;
    let entry = manifest
        .get("versions")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .find(|v| v.get("id").and_then(Value::as_str) == Some(mc_version.as_str()))
        })
        .ok_or_else(|| format!("Mojang không còn phiên bản Minecraft {mc_version}."))?;
    let version_url =
        non_empty(entry, "url").ok_or("Manifest Mojang thiếu đường dẫn phiên bản.")?;
    let details: Value = net::fetch_json(agent, version_url, 8 * 1024 * 1024)?;
    let server = &details["downloads"]["server"];
    let server_url = non_empty(server, "url").ok_or("Phiên bản Mojang này không có server.jar.")?;
    let server_sha1 = non_empty(server, "sha1")
        .filter(|s| is_sha1(s))
        .ok_or("Mojang trả SHA-1 server.jar không hợp lệ.")?
        .to_ascii_lowercase();
    if !lock_sha1.is_empty() && lock_sha1 != server_sha1 {
        return Err(format!(
            "Minecraft {mc_version} trên Mojang không còn khớp bản Horizon này yêu cầu (SHA-1 server.jar khác)."
        ));
    }
    let jar_path = game_dir.join("server.jar");
    job.progress("Đang tải server.jar của Minecraft...", Some(0.0));
    net::download_verified(
        agent,
        server_url,
        &jar_path,
        MAX_SERVER_JAR,
        &mut |frac| {
            let text = match frac {
                Some(f) => format!("Đang tải server.jar của Minecraft ({:.0}%)", f * 100.0),
                None => "Đang tải server.jar của Minecraft...".into(),
            };
            job.progress(text, frac.map(|f| f * 0.4));
        },
        &|| job.cancelled(),
        &|path| {
            let got = net::sha1_file(path)?;
            if !got.eq_ignore_ascii_case(&server_sha1) {
                return Err("server.jar tải về sai SHA-1.".into());
            }
            Ok(())
        },
    )?;
    if job.cancelled() {
        return Err(net::CANCELLED.into());
    }
    let tool = version.preparer();
    job.progress(
        "Đang chuẩn bị tài nguyên Horizon (có thể mất vài phút)...",
        Some(0.5),
    );
    run_tool(
        &tool,
        &["--prepare", "--server-jar", "server.jar"],
        game_dir,
        minecraft_dir,
    )?;
    job.progress("Đang chuẩn bị âm thanh...", Some(0.85));
    // Sounds are best effort: the game still runs without them.
    let _ = run_tool(&tool, &["sounds"], game_dir, minecraft_dir);
    if job.cancelled() {
        return Err(net::CANCELLED.into());
    }
    fs::write(game_dir.join(".prepared"), b"")
        .map_err(|e| format!("Không ghi được dấu chuẩn bị: {e}"))?;
    job.progress("Đã chuẩn bị xong tài nguyên game.", Some(1.0));
    Ok(())
}

/// Checks whether an installed game folder is prepared and still looks complete.
pub fn is_prepared(version: &InstalledVersion) -> bool {
    version.game_dir.join(".prepared").is_file() && version.game_dir.join("resources").is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hlv2-prepare-{tag}-{}-{}",
            std::process::id(),
            crate::models::now_unix()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_research_lock_first() {
        let dir = temp_dir("lock");
        fs::write(
            dir.join("research-lock.json"),
            r#"{"minecraft":{"version":"26.4.1","server_sha1":"20079A472E74225DC17F924AE69EB7710B372F58"}}"#,
        )
        .unwrap();
        fs::write(
            dir.join("PLAY.txt"),
            "Horizon: Minecraft Java Edition 26.3, rewritten",
        )
        .unwrap();
        let (version, sha1) = game_version_in(&dir).unwrap();
        assert_eq!(version, "26.4.1");
        assert_eq!(sha1, "20079a472e74225dc17f924ae69eb7710b372f58");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn falls_back_to_play_txt() {
        let dir = temp_dir("play");
        fs::write(
            dir.join("PLAY.txt"),
            "Horizon: Minecraft Java Edition 26.4.1, rewritten in Rust\n",
        )
        .unwrap();
        let (version, sha1) = game_version_in(&dir).unwrap();
        assert_eq!(version, "26.4.1");
        assert!(sha1.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_missing_or_odd_versions() {
        let dir = temp_dir("bad");
        fs::write(dir.join("PLAY.txt"), "no version here").unwrap();
        assert!(game_version_in(&dir).is_err());
        assert!(!valid_game_version("../26.4"));
        assert!(valid_game_version("26.4.1"));
        let _ = fs::remove_dir_all(&dir);
    }
}
