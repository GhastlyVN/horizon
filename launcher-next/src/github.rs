//! Optional: build mods with GitHub Actions in a private repository on the player's own account.
use crate::core::{R, fetch, hmods};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use std::{fs, thread, time::Duration};

const TEMPLATE: &str = "https://raw.githubusercontent.com/GhastlyVN/Horizon-Native-Instance-Builder/experiment/launcher-mods/templates/user-mod-build.yml";
const REPO: &str = "horizon-mod-builds";

/// Device flow: the player approves in the browser; the token lives only in memory.
pub fn login(show: impl Fn(String)) -> R<String> {
    let id = std::env::var("HORIZON_GITHUB_CLIENT_ID")
        .map_err(|_| "Chưa cấu hình HORIZON_GITHUB_CLIENT_ID (xem README)")?;
    let post = |url: &str, form: &[(&str, &str)]| -> R<Value> {
        Ok(ureq::post(url)
            .set("Accept", "application/json")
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

fn api(
    token: &str,
    method: &str,
    path: &str,
    body: Option<Value>,
) -> Result<Value, Box<ureq::Error>> {
    let request = ureq::request(method, &format!("https://api.github.com{path}"))
        .set("Authorization", &format!("Bearer {token}"))
        .set("User-Agent", "horizon-next");
    let response = match body {
        Some(b) => request.send_json(b),
        None => request.call(),
    }
    .map_err(Box::new)?;
    Ok(response.into_json().unwrap_or(Value::Null))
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

/// Returns the Actions page of the started build.
pub fn build(token: &str, mods: &str) -> R<String> {
    let files = hmods(mods)?;
    let user = api(token, "GET", "/user", None)?["login"]
        .as_str()
        .ok_or("Không đọc được tài khoản")?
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
    if let Ok(Value::Array(old)) = api(token, "GET", &format!("/repos/{repo}/contents/mods"), None)
    {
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
    Ok(format!("https://github.com/{repo}/actions"))
}
