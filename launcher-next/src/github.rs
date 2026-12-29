//! Optional: build mods with GitHub Actions in a private repository on the player's own account.
use crate::core::{R, fetch, hmods, unzip};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

const API: &str = "https://api.github.com";
const TEMPLATE: &str = "https://raw.githubusercontent.com/GhastlyVN/Horizon-Native-Instance-Builder/experiment/launcher-mods/templates/user-mod-build.yml";
const REPO: &str = "horizon-mod-builds";
const ARTIFACT: &str = "horizon-native-windows";

/// Device flow: the player approves in the browser; the token lives only in memory.
pub fn login(show: impl Fn(String)) -> R<String> {
    let id = std::env::var("HORIZON_GITHUB_CLIENT_ID")
        .map_err(|_| "Chưa cấu hình HORIZON_GITHUB_CLIENT_ID (xem README)")?;
    let post = |url: &str, form: &[(&str, &str)]| -> R<Value> {
        Ok(ureq::post(url)
            .set("Accept", "application/json")
            .set("User-Agent", "horizon-next")
            .timeout(Duration::from_secs(25))
            .send_form(form)?
            .into_json()?)
    };
    let start = post(
        "https://github.com/login/device/code",
        &[("client_id", &id), ("scope", "repo workflow")],
    )?;
    let device = start["device_code"]
        .as_str()
        .ok_or("GitHub không cấp mã")?
        .to_owned();
    show(format!(
        "Mở https://github.com/login/device và nhập mã {}",
        start["user_code"].as_str().unwrap_or("?")
    ));
    let mut wait = start["interval"].as_u64().unwrap_or(5);
    for _ in 0..180 {
        thread::sleep(Duration::from_secs(wait));
        let reply = post(
            "https://github.com/login/oauth/access_token",
            &[
                ("client_id", &id),
                ("device_code", &device),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ],
        )?;
        if let Some(token) = reply["access_token"].as_str() {
            return Ok(token.into());
        }
        match reply["error"].as_str() {
            Some("authorization_pending") => {}
            Some("slow_down") => wait += 5,
            _ => break,
        }
    }
    Err("Chưa được cấp quyền (vẫn có thể build local)".into())
}

fn api(token: &str, method: &str, path: &str, body: Option<Value>) -> R<Value> {
    let request = ureq::request(method, &format!("{API}{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("X-GitHub-Api-Version", "2022-11-28")
        .set("User-Agent", "horizon-next")
        .timeout(Duration::from_secs(30));
    let response = match body {
        Some(b) => request.send_json(b),
        None => request.call(),
    };
    match response {
        Ok(r) => Ok(r.into_json().unwrap_or(Value::Null)),
        Err(ureq::Error::Status(code, r)) => {
            let text = r.into_string().unwrap_or_default();
            let msg = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["message"].as_str().map(str::to_owned))
                .unwrap_or(text);
            Err(format!("GitHub {code}: {}", short(&msg, 200)).into())
        }
        Err(e) => Err(format!("Không kết nối được GitHub: {e}").into()),
    }
}

fn short(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn put(token: &str, repo: &str, path: &str, data: &[u8]) -> R<()> {
    let url = format!("/repos/{repo}/contents/{path}");
    let mut body = json!({"message": format!("horizon-next: {path}"), "content": B64.encode(data)});
    if let Ok(old) = api(token, "GET", &url, None) {
        body["sha"] = old["sha"].clone();
    }
    api(token, "PUT", &url, Some(body))?;
    Ok(())
}

pub struct Started {
    pub repo: String,
    pub url: String,
}

/// Uploads the selected `.hmod` files to the player's private build repo and starts a build.
pub fn start(token: &str, mods: &str) -> R<Started> {
    let files = hmods(mods)?;
    let user = api(token, "GET", "/user", None)?["login"]
        .as_str()
        .ok_or("Không đọc được tài khoản GitHub")?
        .to_owned();
    let repo = format!("{user}/{REPO}");
    if api(token, "GET", &format!("/repos/{repo}"), None).is_err() {
        api(
            token,
            "POST",
            "/user/repos",
            Some(json!({"name": REPO, "private": true, "auto_init": true})),
        )?;
        thread::sleep(Duration::from_secs(3));
    }
    let branch = api(token, "GET", &format!("/repos/{repo}"), None)?["default_branch"]
        .as_str()
        .unwrap_or("main")
        .to_owned();
    put(
        token,
        &repo,
        ".github/workflows/build-mods.yml",
        &fetch(TEMPLATE)?,
    )?;
    let names: Vec<String> = files
        .iter()
        .filter_map(|p| Some(p.file_name()?.to_str()?.to_owned()))
        .collect();
    // Remove mods from earlier builds that are no longer selected.
    if let Ok(Value::Array(old)) = api(token, "GET", &format!("/repos/{repo}/contents/mods"), None) {
        for item in old
            .iter()
            .filter(|i| !names.iter().any(|n| i["name"] == n.as_str()))
        {
            let path = item["path"].as_str().unwrap_or_default();
            api(
                token,
                "DELETE",
                &format!("/repos/{repo}/contents/{path}"),
                Some(json!({"message": "remove mod", "sha": item["sha"]})),
            )?;
        }
    }
    for (file, name) in files.iter().zip(&names) {
        if !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-+".contains(c))
        {
            return Err(format!("Đổi tên mod (chỉ chữ, số, . _ - +): {name}").into());
        }
        put(token, &repo, &format!("mods/{name}"), &fs::read(file)?)?;
    }
    api(
        token,
        "POST",
        &format!("/repos/{repo}/actions/workflows/build-mods.yml/dispatches"),
        Some(json!({"ref": branch})),
    )?;
    Ok(Started {
        url: format!("https://github.com/{repo}/actions"),
        repo,
    })
}

/// UTC timestamp in the format GitHub uses for `created_at`.
fn iso8601(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

fn find_run(token: &str, repo: &str, since: u64) -> R<Option<u64>> {
    let runs = api(
        token,
        "GET",
        &format!("/repos/{repo}/actions/workflows/build-mods.yml/runs?event=workflow_dispatch&per_page=10"),
        None,
    )?;
    let since = iso8601(since);
    Ok(runs["workflow_runs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| {
            r["created_at"]
                .as_str()
                .is_some_and(|created| created >= since.as_str())
        })
        .and_then(|r| r["id"].as_u64()))
}

fn read_limited(response: ureq::Response) -> R<Vec<u8>> {
    let mut data = Vec::new();
    response
        .into_reader()
        .take(1 << 30)
        .read_to_end(&mut data)?;
    Ok(data)
}

/// Downloads an Actions artifact; the first response redirects to a signed storage URL.
fn download_artifact(token: &str, url: &str) -> R<Vec<u8>> {
    let follow = |response: ureq::Response| -> R<Vec<u8>> {
        let location = response
            .header("location")
            .filter(|l| l.starts_with("https://"))
            .ok_or("GitHub không trả liên kết tải artifact")?
            .to_owned();
        let response = ureq::get(location.as_str())
            .set("User-Agent", "horizon-next")
            .timeout(Duration::from_secs(600))
            .call()?;
        read_limited(response)
    };
    let response = ureq::AgentBuilder::new()
        .redirects(0)
        .build()
        .get(url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", "horizon-next")
        .timeout(Duration::from_secs(120))
        .call();
    match response {
        Ok(r) if (300..400).contains(&r.status()) => follow(r),
        Ok(r) => read_limited(r),
        Err(ureq::Error::Status(code, r)) if (300..400).contains(&code) => follow(r),
        Err(ureq::Error::Status(code, r)) => Err(format!(
            "Tải artifact lỗi ({code}): {}",
            short(&r.into_string().unwrap_or_default(), 200)
        )
        .into()),
        Err(e) => Err(format!("Không tải được artifact: {e}").into()),
    }
}

fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])
}

fn dir_has_client(dir: &Path) -> bool {
    dir.join("horizon-client.exe").is_file()
        || dir.join("horizon-windows-x64").join("horizon-client.exe").is_file()
}

/// Finds the built version folder in an extracted artifact: the folder named `native-*` that
/// holds the game, else whichever folder holds it (renamed to a fresh `native-github-*`).
fn find_native_dir(staging: &Path) -> R<(PathBuf, String)> {
    let mut stack = vec![(staging.to_path_buf(), 0usize)];
    let mut fallback: Option<PathBuf> = None;
    while let Some((dir, depth)) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with("native-") && dir_has_client(&path) && plain_name(&name) {
                return Ok((path, name));
            }
            if fallback.is_none() && dir_has_client(&path) {
                fallback = Some(path.clone());
            }
            if depth < 4 {
                stack.push((path, depth + 1));
            }
        }
    }
    let dir = fallback.ok_or("Artifact build không có horizon-client.exe")?;
    let name = format!("native-github-{}", crate::config::now());
    Ok((dir, name))
}

fn install_native_zip(zip: &[u8], base: &Path) -> R<String> {
    fs::create_dir_all(base)?;
    let staging = base.join(format!(
        ".native-{}-{}.part",
        std::process::id(),
        crate::config::now()
    ));
    let _ = fs::remove_dir_all(&staging);
    fs::create_dir_all(&staging)?;
    let result = (|| -> R<String> {
        unzip(zip, &staging)?;
        let (source, name) = find_native_dir(&staging)?;
        let target = base.join(&name);
        let _ = fs::remove_dir_all(&target);
        fs::rename(&source, &target)?;
        fs::write(target.join(".installed"), "")?;
        Ok(name)
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Starts a build, follows it on GitHub, downloads its artifact and installs it as a version.
/// Returns the installed version folder name.
pub fn build_and_install(
    token: &str,
    mods: &str,
    say: &dyn Fn(String),
    cancel: &dyn Fn() -> bool,
) -> R<String> {
    let since = crate::config::now().saturating_sub(15);
    let started = start(token, mods)?;
    say(format!("Đã gửi yêu cầu build: {}", started.url));
    let mut run_id = None;
    for _ in 0..30 {
        if cancel() {
            return Err("Đã dừng theo dõi build (build vẫn tiếp tục trên GitHub)".into());
        }
        if let Some(id) = find_run(token, &started.repo, since)? {
            run_id = Some(id);
            break;
        }
        thread::sleep(Duration::from_secs(2));
    }
    let run_id = run_id.ok_or("Không tìm thấy lượt build vừa gửi (mở GitHub Actions để xem)")?;
    let mut last = String::new();
    let run = loop {
        if cancel() {
            return Err("Đã dừng theo dõi build (build vẫn tiếp tục trên GitHub)".into());
        }
        let run = api(
            token,
            "GET",
            &format!("/repos/{}/actions/runs/{run_id}", started.repo),
            None,
        )?;
        let status = run["status"].as_str().unwrap_or("queued");
        let conclusion = run["conclusion"].as_str().unwrap_or("");
        let state = if conclusion.is_empty() {
            status.to_owned()
        } else {
            format!("{status} ({conclusion})")
        };
        if state != last {
            last = state.clone();
            say(format!("Build GitHub: {state}"));
        }
        if status == "completed" {
            break run;
        }
        for _ in 0..15 {
            if cancel() {
                return Err("Đã dừng theo dõi build (build vẫn tiếp tục trên GitHub)".into());
            }
            thread::sleep(Duration::from_secs(1));
        }
    };
    if run["conclusion"].as_str() != Some("success") {
        return Err(format!(
            "Build GitHub kết thúc: {}",
            run["conclusion"].as_str().unwrap_or("không rõ")
        )
        .into());
    }
    let artifacts = api(
        token,
        "GET",
        &format!(
            "/repos/{}/actions/runs/{run_id}/artifacts",
            started.repo
        ),
        None,
    )?;
    let artifact = artifacts["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| {
            a["name"].as_str() == Some(ARTIFACT) && !a["expired"].as_bool().unwrap_or(false)
        })
        .ok_or("Build xong nhưng thiếu artifact horizon-native-windows")?;
    let url = artifact["archive_download_url"]
        .as_str()
        .ok_or("Artifact thiếu liên kết tải")?;
    say("Đang tải bản build...".into());
    let zip = download_artifact(token, url)?;
    say("Đang cài bản build...".into());
    install_native_zip(&zip, &crate::core::versions_dir())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso8601_matches_github_timestamps() {
        assert_eq!(iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(iso8601(1_700_000_000), "2023-11-14T22:13:20Z");
        assert_eq!(iso8601(1_767_225_600), "2026-01-01T00:00:00Z");
    }

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("horizon-next-gh-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn native_version_folder_is_found_in_artifact_layouts() {
        let staging = temp("a");
        let root = staging.join("horizon-native-windows");
        let build = root.join("native-83f15fa-0123456789ab");
        fs::create_dir_all(&build).unwrap();
        fs::write(build.join("horizon-client.exe"), b"x").unwrap();
        let (dir, name) = find_native_dir(&staging).unwrap();
        assert_eq!(name, "native-83f15fa-0123456789ab");
        assert_eq!(dir, build);
        let _ = fs::remove_dir_all(&staging);

        let staging = temp("b");
        let flat = staging.join("horizon-native-windows");
        fs::create_dir_all(flat.join("horizon-windows-x64")).unwrap();
        fs::write(flat.join("horizon-windows-x64").join("horizon-client.exe"), b"x").unwrap();
        let (dir, name) = find_native_dir(&staging).unwrap();
        assert_eq!(dir, flat);
        assert!(name.starts_with("native-github-"));
        let _ = fs::remove_dir_all(&staging);

        let staging = temp("c");
        fs::create_dir_all(&staging).unwrap();
        assert!(find_native_dir(&staging).is_err());
        let _ = fs::remove_dir_all(&staging);
    }
}
