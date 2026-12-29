//! Ely.by OAuth2 sign-in (Device Code, no password in the launcher) and token refresh.
use crate::config::{Account, now};
use crate::core::R;
use serde_json::{Value, json};
use std::{thread, time::{Duration, Instant}};

const CLIENT_ID: &str = "horizon-launcher2";
const SCOPES: &str = "account_info offline_access minecraft_server_session";
const DEVICE_URL: &str = "https://account.ely.by/api/oauth2/v1/devicecode";
const TOKEN_URL: &str = "https://account.ely.by/api/oauth2/v1/token";
const PROFILE_URL: &str = "https://account.ely.by/api/mojang/services/minecraft/profile";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const DEFAULT_DEVICE_URI: &str = "https://account.ely.by/device";
const MAX_OFFLINE_POLLS: u32 = 6;

fn client_id() -> String {
    std::env::var("HORIZON_ELY_CLIENT_ID")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| CLIENT_ID.into())
}

/// Public information shown while the player approves the sign-in in a browser.
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    pub expires_at: u64,
    device_code: String,
}

pub enum Poll {
    Pending,
    SlowDown,
    Done(Account),
    Offline(String),
    Fatal(String),
}

fn message(body: &Value, fallback: &str) -> String {
    body["error_description"]
        .as_str()
        .or_else(|| body["message"].as_str())
        .or_else(|| body["error"].as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(fallback)
        .to_owned()
}

fn post_form(url: &str, form: &[(&str, &str)]) -> Result<(u16, Value), String> {
    let response = ureq::post(url)
        .set("Accept", "application/json")
        .set("User-Agent", "horizon-next")
        .timeout(Duration::from_secs(25))
        .send_form(form);
    match response {
        Ok(r) => {
            let status = r.status();
            Ok((status, r.into_json::<Value>().unwrap_or(Value::Null)))
        }
        Err(ureq::Error::Status(code, r)) => {
            Ok((code, r.into_json::<Value>().unwrap_or(Value::Null)))
        }
        Err(e) => Err(format!("Không kết nối được Ely.by: {e}")),
    }
}

pub fn device_start() -> Result<DeviceCode, String> {
    let cid = client_id();
    let (status, body) = post_form(DEVICE_URL, &[("client_id", &cid), ("scope", SCOPES)])?;
    if status != 200 {
        return Err(format!(
            "Ely.by không cấp mã đăng nhập: {}",
            message(&body, "lỗi không rõ")
        ));
    }
    let field = |name: &str| body[name].as_str().filter(|s| !s.is_empty());
    let user_code = field("user_code").ok_or("Ely.by không trả mã người dùng")?;
    let device_code = field("device_code").ok_or("Ely.by không trả device code")?;
    // Only ever send the player to Ely.by's own HTTPS page.
    let verification_uri = field("verification_uri")
        .filter(|u| u.starts_with("https://account.ely.by/") || *u == "https://account.ely.by")
        .unwrap_or(DEFAULT_DEVICE_URI);
    let interval = body["interval"].as_u64().unwrap_or(5).clamp(1, 60);
    let expires_in = body["expires_in"].as_u64().unwrap_or(900);
    Ok(DeviceCode {
        user_code: user_code.to_owned(),
        verification_uri: verification_uri.to_owned(),
        interval,
        expires_at: now().saturating_add(expires_in),
        device_code: device_code.to_owned(),
    })
}

pub fn device_poll(code: &DeviceCode) -> Poll {
    let cid = client_id();
    let (status, body) = match post_form(
        TOKEN_URL,
        &[
            ("grant_type", DEVICE_GRANT),
            ("client_id", &cid),
            ("device_code", &code.device_code),
        ],
    ) {
        Ok(answer) => answer,
        Err(e) => return Poll::Offline(e),
    };
    if status == 200 {
        return match account_from_token_response(&body, None) {
            Ok(account) => Poll::Done(account),
            Err(e) => Poll::Offline(e.to_string()),
        };
    }
    if status >= 500 || status == 429 || status == 408 {
        return Poll::Offline(message(&body, "Ely.by tạm thời không khả dụng"));
    }
    match body["error"].as_str() {
        Some("authorization_pending") => Poll::Pending,
        Some("slow_down") => Poll::SlowDown,
        Some("expired_token") => Poll::Fatal("Mã đăng nhập đã hết hạn, hãy thử lại".into()),
        Some("access_denied") | Some("authorization_declined") => {
            Poll::Fatal("Bạn đã từ chối đăng nhập Ely.by".into())
        }
        _ => Poll::Fatal(message(&body, "Ely.by từ chối đăng nhập")),
    }
}

/// Runs the whole Device Code flow, calling `show` with the code and waiting for approval.
pub fn login(show: &dyn Fn(String), cancel: &dyn Fn() -> bool) -> R<Account> {
    let code = device_start()?;
    show(format!(
        "Mở {} và nhập mã {} (mã hết hạn sau {} phút)",
        code.verification_uri,
        code.user_code,
        (code.expires_at.saturating_sub(now()) / 60).max(1)
    ));
    let mut interval = code.interval;
    let mut offline = 0u32;
    loop {
        let until = Instant::now() + Duration::from_secs(interval);
        while Instant::now() < until {
            if cancel() {
                return Err("Đã huỷ đăng nhập Ely.by".into());
            }
            thread::sleep(Duration::from_millis(200));
        }
        if cancel() {
            return Err("Đã huỷ đăng nhập Ely.by".into());
        }
        if now() >= code.expires_at {
            return Err("Mã đăng nhập đã hết hạn, hãy thử lại".into());
        }
        match device_poll(&code) {
            Poll::Pending => offline = 0,
            Poll::SlowDown => {
                offline = 0;
                interval = (interval + 5).min(60);
            }
            Poll::Offline(reason) => {
                offline += 1;
                interval = (interval * 2).min(60);
                if offline >= MAX_OFFLINE_POLLS {
                    return Err(format!("Không kết nối được Ely.by: {reason}").into());
                }
            }
            Poll::Fatal(reason) => return Err(reason.into()),
            Poll::Done(account) => return Ok(account),
        }
    }
}

/// Result of trying to renew a saved sign-in.
pub enum Refresh {
    Renewed(Account),
    /// Ely.by refused the refresh token: sign in again.
    Rejected(String),
    /// Network or server trouble: keep the saved account and try again later.
    Offline(String),
}

pub fn refresh(account: &Account) -> Refresh {
    if account.refresh_token.is_empty() {
        return Refresh::Rejected("Không có refresh token".into());
    }
    let cid = client_id();
    let response = ureq::post(TOKEN_URL)
        .set("Accept", "application/json")
        .set("User-Agent", "horizon-next")
        .timeout(Duration::from_secs(25))
        .send_form(&[
            ("client_id", cid.as_str()),
            ("scope", SCOPES),
            ("refresh_token", account.refresh_token.as_str()),
            ("grant_type", "refresh_token"),
        ]);
    match response {
        Ok(r) => {
            let body = r.into_json::<Value>().unwrap_or(Value::Null);
            match account_from_token_response(&body, Some(&account.refresh_token)) {
                Ok(renewed) => Refresh::Renewed(renewed),
                Err(e) => Refresh::Offline(e.to_string()),
            }
        }
        Err(ureq::Error::Status(code, r)) if code >= 500 || code == 429 || code == 408 => {
            let body = r.into_json::<Value>().unwrap_or(Value::Null);
            Refresh::Offline(message(&body, "Ely.by tạm thời không khả dụng"))
        }
        Err(ureq::Error::Status(_, r)) => {
            let body = r.into_json::<Value>().unwrap_or(Value::Null);
            Refresh::Rejected(message(&body, "Ely.by từ chối làm mới phiên đăng nhập"))
        }
        Err(e) => Refresh::Offline(format!("Không kết nối được Ely.by: {e}")),
    }
}

fn parse_tokens(body: &Value) -> Result<(String, Option<String>, u64), String> {
    let access = body["access_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Ely.by không trả access token")?
        .to_owned();
    let refresh = body["refresh_token"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let expires_in = body["expires_in"].as_u64().unwrap_or(86400).max(1);
    Ok((access, refresh, now().saturating_add(expires_in)))
}

fn account_from_token_response(body: &Value, old_refresh: Option<&str>) -> R<Account> {
    let (access_token, refresh, expires_at) = parse_tokens(body)?;
    let refresh_token = refresh
        .or_else(|| old_refresh.map(str::to_owned))
        .ok_or("Ely.by không trả refresh token")?;
    let (name, uuid) = profile(&access_token)?;
    Ok(Account {
        name,
        uuid,
        access_token,
        refresh_token,
        expires_at,
    })
}

fn profile(access_token: &str) -> Result<(String, String), String> {
    let response = ureq::get(PROFILE_URL)
        .set("Authorization", &format!("Bearer {access_token}"))
        .set("Accept", "application/json")
        .set("User-Agent", "horizon-next")
        .timeout(Duration::from_secs(20))
        .call();
    let body: Value = match response {
        Ok(r) => r.into_json().unwrap_or(Value::Null),
        Err(ureq::Error::Status(404, _)) => {
            return Err(
                "Tài khoản Ely.by này chưa có hồ sơ Minecraft. Hãy tạo hồ sơ tại minecraft.net rồi đăng nhập lại."
                    .into(),
            );
        }
        Err(ureq::Error::Status(code, r)) => {
            let body: Value = r.into_json().unwrap_or(Value::Null);
            return Err(format!(
                "Ely.by không lấy được hồ sơ ({code}): {}",
                message(&body, "lỗi không rõ")
            ));
        }
        Err(e) => return Err(format!("Không kết nối được Ely.by: {e}")),
    };
    parse_profile(&body)
}

fn parse_profile(body: &Value) -> Result<(String, String), String> {
    // The Mojang-shaped profile says `id`/`name`; the account record says `uuid`/`username`.
    let raw_uuid = body["uuid"]
        .as_str()
        .or_else(|| body["id"].as_str())
        .ok_or("Ely.by không trả UUID tài khoản")?;
    let uuid = raw_uuid.replace('-', "").to_lowercase();
    if uuid.len() != 32 || !uuid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Ely.by trả UUID không hợp lệ".into());
    }
    let name = body["username"]
        .as_str()
        .or_else(|| body["name"].as_str())
        .ok_or("Ely.by không trả tên tài khoản")?;
    if !(3..=16).contains(&name.chars().count())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("Ely.by trả tên nhân vật Minecraft không hợp lệ".into());
    }
    Ok((name.to_owned(), uuid))
}

/// The session JSON the game reads from standard input (never written to disk).
pub fn session(account: &Account) -> Value {
    json!({
        "name": account.name,
        "uuid": account.uuid,
        "access_token": account.access_token,
        "user_type": "elyby",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_from_both_ely_shapes_are_accepted() {
        assert_eq!(
            parse_profile(&json!({"id": "069a79f4-44e9-4726-a5be-fca90e38aaf5", "name": "Notch"})).unwrap(),
            ("Notch".into(), "069a79f444e94726a5befca90e38aaf5".into())
        );
        assert_eq!(
            parse_profile(&json!({"uuid": "069A79F444E94726A5BEFCA90E38AAF5", "username": "Alex_1"})).unwrap(),
            ("Alex_1".into(), "069a79f444e94726a5befca90e38aaf5".into())
        );
        assert!(parse_profile(&json!({"id": "short", "name": "Notch"})).is_err());
        assert!(parse_profile(&json!({"id": "069a79f444e94726a5befca90e38aaf5", "name": "no space"})).is_err());
        assert!(parse_profile(&json!({"id": "069a79f444e94726a5befca90e38aaf5", "name": "ab"})).is_err());
    }

    #[test]
    fn tokens_and_session_have_the_expected_fields() {
        let (access, refresh, expires_at) = parse_tokens(&json!({
            "access_token": "tok", "refresh_token": "ref", "expires_in": 60
        }))
        .unwrap();
        assert_eq!(access, "tok");
        assert_eq!(refresh.as_deref(), Some("ref"));
        assert!(expires_at >= now() + 59);
        assert!(parse_tokens(&json!({"refresh_token": "only"})).is_err());

        let account = Account {
            name: "Alex".into(),
            uuid: "0123456789abcdef0123456789abcdef".into(),
            access_token: "tok".into(),
            refresh_token: "ref".into(),
            expires_at: 0,
        };
        let s = session(&account);
        assert_eq!(s["user_type"], "elyby");
        assert_eq!(s["name"], "Alex");
        assert_eq!(s["access_token"], "tok");
    }
}
