//! Ely.by OAuth2 device-code sign-in, token refresh and local credential storage.
//! Access and refresh tokens only ever live in the worker and in the protected credentials file;
//! the UI sees [`Account`] summaries.

use crate::models::{Account, now_unix};
use crate::net;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const DEVICE_CODE_URL: &str = "https://account.ely.by/api/oauth2/v1/devicecode";
const TOKEN_URL: &str = "https://account.ely.by/api/oauth2/v1/token";
const INFO_URL: &str = "https://account.ely.by/api/mojang/services/minecraft/profile";
const DEVICE_VERIFICATION_URL: &str = "https://account.ely.by/device";
const SCOPES: &str = "account_info offline_access minecraft_server_session";
const DEVICE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";
const DEFAULT_ELY_CLIENT_ID: &str = "horizon-launcher2";
const REFRESH_EARLY_SECS: u64 = 300;
const MAX_OFFLINE_POLLS: u32 = 4;
const MAX_POLL_INTERVAL: u64 = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    pub uuid: String,
    pub name: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct StoredAccount {
    pub profile: Profile,
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: u64,
}

impl StoredAccount {
    pub fn summary(&self) -> Account {
        Account {
            uuid: self.profile.uuid.clone(),
            name: self.profile.name.clone(),
            expires_at: self.expires_at,
        }
    }
}

impl std::fmt::Debug for StoredAccount {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StoredAccount")
            .field("profile", &self.profile)
            .field("access_token", &"<hidden>")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "<hidden>"),
            )
            .field("expires_at", &self.expires_at)
            .finish()
    }
}

#[derive(Clone)]
pub struct DeviceCode {
    pub user_code: String,
    pub verification_uri: String,
    pub interval: u64,
    expires_at: u64,
    device_code: String,
}

impl std::fmt::Debug for DeviceCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DeviceCode")
            .field("user_code", &self.user_code)
            .field("verification_uri", &self.verification_uri)
            .field("interval", &self.interval)
            .field("device_code", &"<hidden>")
            .finish()
    }
}

pub enum DevicePoll {
    Pending,
    SlowDown,
    Offline(String),
    Done(StoredAccount),
}

pub enum RefreshOutcome {
    Refreshed(StoredAccount),
    Rejected(String),
    /// Refresh token was rotated even though the profile lookup failed; keep the new one.
    Unavailable(String, Option<String>),
}

/// Reads the optional `horizon-launcher.toml` beside the executable.
fn sidecar_ely_client_id() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    let text = fs::read_to_string(exe.parent()?.join("horizon-launcher.toml")).ok()?;
    let value: toml::Value = toml::from_str(&text).ok()?;
    value
        .get("HORIZON_ELY_CLIENT_ID")
        .and_then(|v| v.as_str())
        .map(str::to_owned)
}

pub fn resolve_client_id(
    config: Option<&str>,
    env: Option<&str>,
    built_in: &str,
) -> Option<String> {
    config
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| env.map(str::trim).filter(|v| !v.is_empty()))
        .or_else(|| {
            let b = built_in.trim();
            (!b.is_empty()).then(|| b.to_owned())
        })
        .map(str::to_owned)
}

pub fn client_id() -> Option<String> {
    let env = std::env::var("HORIZON_ELY_CLIENT_ID").ok();
    resolve_client_id(
        sidecar_ely_client_id().as_deref(),
        env.as_deref(),
        DEFAULT_ELY_CLIENT_ID,
    )
}

fn string_field(body: &Value, key: &str) -> Option<String> {
    body.get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

fn error_message(body: &Value, fallback: &str) -> String {
    ["error_description", "message", "error"]
        .iter()
        .find_map(|key| string_field(body, key))
        .unwrap_or_else(|| fallback.to_owned())
}

fn bounded_interval(seconds: u64) -> u64 {
    seconds.clamp(1, MAX_POLL_INTERVAL)
}

/// OAuth polling sleeps in short slices so cancellation stays quick.
fn post_form(
    agent: &ureq::Agent,
    url: &str,
    form: &[(&str, &str)],
) -> Result<(u16, Value), String> {
    let result = agent
        .post(url)
        .set("Accept", "application/json")
        .send_form(form);
    match result {
        Ok(resp) => {
            let status = resp.status();
            let text = resp.into_string().unwrap_or_default();
            Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
        }
        Err(ureq::Error::Status(code, resp)) => {
            let text = resp.into_string().unwrap_or_default();
            Ok((code, serde_json::from_str(&text).unwrap_or(Value::Null)))
        }
        Err(ureq::Error::Transport(t)) => Err(format!(
            "Không kết nối được Ely.by. Kiểm tra mạng rồi thử lại. ({t})"
        )),
    }
}

pub fn request_device_code(agent: &ureq::Agent, client_id: &str) -> Result<DeviceCode, String> {
    let (status, body) = post_form(
        agent,
        DEVICE_CODE_URL,
        &[("client_id", client_id), ("scope", SCOPES)],
    )?;
    let user_code = string_field(&body, "user_code");
    let device_code = string_field(&body, "device_code");
    match (status, user_code, device_code) {
        (200, Some(user_code), Some(device_code)) => {
            let verification_uri = string_field(&body, "verification_uri")
                .filter(|u| u.starts_with("https://account.ely.by/"))
                .unwrap_or_else(|| DEVICE_VERIFICATION_URL.to_owned());
            let expires_in = body
                .get("expires_in")
                .and_then(Value::as_u64)
                .unwrap_or(900);
            Ok(DeviceCode {
                user_code,
                verification_uri,
                interval: bounded_interval(
                    body.get("interval").and_then(Value::as_u64).unwrap_or(5),
                ),
                expires_at: now_unix().saturating_add(expires_in),
                device_code,
            })
        }
        _ => Err(error_message(&body, "Không lấy được mã đăng nhập Ely.by.")),
    }
}

pub fn poll_device(
    agent: &ureq::Agent,
    client_id: &str,
    code: &DeviceCode,
) -> Result<DevicePoll, String> {
    let answer = post_form(
        agent,
        TOKEN_URL,
        &[
            ("grant_type", DEVICE_GRANT),
            ("client_id", client_id),
            ("device_code", &code.device_code),
        ],
    );
    let (status, body) = match answer {
        Ok(v) => v,
        Err(e) => return Ok(DevicePoll::Offline(e)),
    };
    if status >= 500 || status == 429 || status == 408 {
        return Ok(DevicePoll::Offline(error_message(
            &body,
            "Ely.by đang bận, sẽ thử lại.",
        )));
    }
    match body.get("error").and_then(Value::as_str) {
        Some("authorization_pending") => return Ok(DevicePoll::Pending),
        Some("slow_down") => return Ok(DevicePoll::SlowDown),
        Some("expired_token") => {
            return Err("Mã đăng nhập Ely.by đã hết hạn. Hãy bắt đầu lại.".into());
        }
        Some("access_denied") | Some("authorization_declined") => {
            return Err("Bạn đã từ chối đăng nhập Ely.by.".into());
        }
        _ => {}
    }
    tokens_from(agent, status, &body, None)
        .map(DevicePoll::Done)
        .map_err(|e| format!("Đăng nhập Ely.by thất bại: {e}"))
}

/// Polls until the browser sign-in finishes, the code expires, or `cancelled` becomes true.
pub fn wait_for_device_code(
    agent: &ureq::Agent,
    client_id: &str,
    code: &DeviceCode,
    cancelled: &dyn Fn() -> bool,
) -> Result<StoredAccount, String> {
    let mut interval = code.interval;
    let mut offline = 0u32;
    loop {
        let until = Instant::now() + Duration::from_secs(interval);
        while Instant::now() < until {
            if cancelled() {
                return Err(net::CANCELLED.into());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        if cancelled() {
            return Err(net::CANCELLED.into());
        }
        if now_unix() >= code.expires_at {
            return Err("Mã đăng nhập Ely.by đã hết hạn. Hãy bắt đầu lại.".into());
        }
        match poll_device(agent, client_id, code)? {
            DevicePoll::Pending => offline = 0,
            DevicePoll::SlowDown => {
                offline = 0;
                interval = (interval + 5).min(MAX_POLL_INTERVAL);
            }
            DevicePoll::Offline(message) => {
                offline += 1;
                interval = (interval * 2).min(MAX_POLL_INTERVAL);
                if offline >= MAX_OFFLINE_POLLS {
                    return Err(message);
                }
            }
            DevicePoll::Done(account) => return Ok(account),
        }
    }
}

fn tokens_from(
    agent: &ureq::Agent,
    status: u16,
    body: &Value,
    fallback_refresh: Option<&str>,
) -> Result<StoredAccount, String> {
    if status != 200 {
        return Err(error_message(body, "Ely.by từ chối đăng nhập."));
    }
    let access_token =
        string_field(body, "access_token").ok_or("Ely.by không trả access token.")?;
    let expires_in = body
        .get("expires_in")
        .and_then(Value::as_u64)
        .unwrap_or(86_400);
    let profile = fetch_profile(agent, &access_token)?;
    Ok(StoredAccount {
        profile,
        access_token,
        refresh_token: string_field(body, "refresh_token")
            .or_else(|| fallback_refresh.map(str::to_owned)),
        expires_at: now_unix().saturating_add(expires_in),
    })
}

fn fetch_profile(agent: &ureq::Agent, access_token: &str) -> Result<Profile, String> {
    let result = agent
        .get(INFO_URL)
        .set("Authorization", &format!("Bearer {access_token}"))
        .set("Accept", "application/json")
        .call();
    let body: Value = match result {
        Ok(resp) => {
            let text = resp.into_string().unwrap_or_default();
            serde_json::from_str(&text).unwrap_or(Value::Null)
        }
        Err(ureq::Error::Status(404, _)) => {
            return Err("Tài khoản Ely.by này chưa có profile Minecraft.".into());
        }
        Err(ureq::Error::Status(code, _)) => {
            return Err(format!("Ely.by không trả được hồ sơ (HTTP {code})."));
        }
        Err(ureq::Error::Transport(_)) => {
            return Err("Không kết nối được Ely.by để đọc hồ sơ.".into());
        }
    };
    parse_profile(&body)
}

/// The Mojang-shaped profile says `uuid`/`id` and `username`/`name`.
pub fn parse_profile(body: &Value) -> Result<Profile, String> {
    let uuid = ["uuid", "id"]
        .iter()
        .find_map(|k| string_field(body, k))
        .ok_or("Ely.by không trả UUID tài khoản.")?
        .replace('-', "")
        .to_ascii_lowercase();
    if uuid.len() != 32 || !uuid.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Ely.by trả UUID tài khoản không hợp lệ.".into());
    }
    let name = ["username", "name"]
        .iter()
        .find_map(|k| string_field(body, k))
        .ok_or("Ely.by không trả tên tài khoản.")?;
    if !(3..=16).contains(&name.chars().count())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("Ely.by trả tên Minecraft không hợp lệ.".into());
    }
    Ok(Profile { uuid, name })
}

pub fn refresh(agent: &ureq::Agent, client_id: &str, refresh_token: &str) -> RefreshOutcome {
    let answer = post_form(
        agent,
        TOKEN_URL,
        &[
            ("client_id", client_id),
            ("scope", SCOPES),
            ("refresh_token", refresh_token),
            ("grant_type", "refresh_token"),
        ],
    );
    let (status, body) = match answer {
        Ok(v) => v,
        Err(e) => return RefreshOutcome::Unavailable(e, None),
    };
    if status != 200 {
        let msg = error_message(&body, "Ely.by từ chối làm mới phiên.");
        if status >= 500 || status == 429 || status == 408 {
            return RefreshOutcome::Unavailable(msg, None);
        }
        return RefreshOutcome::Rejected(msg);
    }
    let rotated = string_field(&body, "refresh_token");
    match tokens_from(agent, status, &body, Some(refresh_token)) {
        Ok(account) => RefreshOutcome::Refreshed(account),
        Err(e) => RefreshOutcome::Unavailable(e, rotated),
    }
}

pub fn session_json(account: &StoredAccount) -> String {
    serde_json::json!({
        "name": account.profile.name,
        "uuid": account.profile.uuid,
        "access_token": account.access_token,
        "user_type": "elyby",
    })
    .to_string()
}

/// Returns an account whose access token is valid for at least five more minutes, refreshing it
/// first when needed. A refused refresh removes nothing: the next successful refresh or sign-in
/// replaces the stored credentials, and a hard-expired session returns an error asking to sign in.
pub fn ensure_fresh(base: &Path, agent: &ureq::Agent) -> Result<StoredAccount, String> {
    let mut account = load_stored(base).ok_or("Bạn chưa đăng nhập Ely.by.")?;
    let now = now_unix();
    if account.expires_at > now + REFRESH_EARLY_SECS {
        return Ok(account);
    }
    let Some(refresh_token) = account.refresh_token.clone() else {
        return if account.expires_at > now {
            Ok(account)
        } else {
            Err("Phiên Ely.by đã hết hạn. Hãy đăng nhập lại.".into())
        };
    };
    let client_id = client_id().ok_or("Bản launcher này thiếu Ely.by client ID.")?;
    match refresh(agent, &client_id, &refresh_token) {
        RefreshOutcome::Refreshed(fresh) => {
            save_account(base, &fresh)?;
            Ok(fresh)
        }
        RefreshOutcome::Rejected(message) => Err(format!(
            "Phiên Ely.by đã hết hạn hoặc bị thu hồi ({message}). Hãy đăng nhập lại."
        )),
        RefreshOutcome::Unavailable(message, rotated) => {
            if let Some(token) = rotated {
                account.refresh_token = Some(token);
                let _ = save_account(base, &account);
            }
            if account.expires_at > now {
                Ok(account)
            } else {
                Err(format!("Không làm mới được phiên Ely.by: {message}"))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Credential storage: DPAPI on Windows, owner-only file permissions elsewhere.

pub fn credentials_path(base: &Path) -> PathBuf {
    base.join("credentials.dat")
}

pub fn save_account(base: &Path, account: &StoredAccount) -> Result<(), String> {
    let json = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    let protected = platform_protect(&json)?;
    let path = credentials_path(base);
    crate::store::write_atomic(&path, &protected)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

pub fn load_stored(base: &Path) -> Option<StoredAccount> {
    let bytes = fs::read(credentials_path(base)).ok()?;
    let json = platform_unprotect(&bytes)?;
    serde_json::from_slice(&json).ok()
}

pub fn load_summary(base: &Path) -> Option<Account> {
    load_stored(base).map(|a| a.summary())
}

pub fn clear_account(base: &Path) -> Result<(), String> {
    let path = credentials_path(base);
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("Không xóa được thông tin đăng nhập: {e}")),
    }
}

#[cfg(windows)]
fn platform_protect(data: &[u8]) -> Result<Vec<u8>, String> {
    dpapi::protect(data)
        .ok_or_else(|| "Không mã hóa được thông tin đăng nhập bằng Windows DPAPI.".into())
}

#[cfg(windows)]
fn platform_unprotect(data: &[u8]) -> Option<Vec<u8>> {
    dpapi::unprotect(data)
}

#[cfg(not(windows))]
fn platform_protect(data: &[u8]) -> Result<Vec<u8>, String> {
    Ok(data.to_vec())
}

#[cfg(not(windows))]
fn platform_unprotect(data: &[u8]) -> Option<Vec<u8>> {
    Some(data.to_vec())
}

#[cfg(windows)]
mod dpapi {
    use core::ffi::c_void;

    #[repr(C)]
    struct DataBlob {
        cb_data: u32,
        pb_data: *mut u8,
    }

    const CRYPTPROTECT_UI_FORBIDDEN: u32 = 0x1;

    #[link(name = "crypt32")]
    unsafe extern "system" {
        fn CryptProtectData(
            p_data_in: *const DataBlob,
            sz_data_descr: *const u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            p_data_in: *const DataBlob,
            ppsz_data_descr: *mut *mut u16,
            p_optional_entropy: *const DataBlob,
            pv_reserved: *mut c_void,
            p_prompt: *const c_void,
            dw_flags: u32,
            p_data_out: *mut DataBlob,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LocalFree(h_mem: *mut c_void) -> *mut c_void;
    }

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        if data.is_empty() {
            return None;
        }
        let input = DataBlob {
            cb_data: data.len() as u32,
            pb_data: data.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        // SAFETY: pointers are valid for the duration of the call; Windows allocates `output`.
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pb_data.is_null() {
            return None;
        }
        // SAFETY: CryptProtectData returned a buffer of cb_data bytes, freed once with LocalFree.
        let bytes = unsafe {
            let slice =
                std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec();
            LocalFree(output.pb_data as *mut c_void);
            slice
        };
        Some(bytes)
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        if data.is_empty() {
            return None;
        }
        let input = DataBlob {
            cb_data: data.len() as u32,
            pb_data: data.as_ptr() as *mut u8,
        };
        let mut output = DataBlob {
            cb_data: 0,
            pb_data: std::ptr::null_mut(),
        };
        // SAFETY: pointers are valid for the duration of the call; Windows allocates `output`.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 || output.pb_data.is_null() {
            return None;
        }
        // SAFETY: CryptUnprotectData returned a buffer of cb_data bytes, freed once with LocalFree.
        let bytes = unsafe {
            let slice =
                std::slice::from_raw_parts(output.pb_data, output.cb_data as usize).to_vec();
            LocalFree(output.pb_data as *mut c_void);
            slice
        };
        Some(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn profile_accepts_both_shapes() {
        let p = parse_profile(&json!({"id": "069A79F444E94726A5BEFCA90E38AAF5", "name": "Alex"}))
            .unwrap();
        assert_eq!(p.uuid, "069a79f444e94726a5befca90e38aaf5");
        assert_eq!(p.name, "Alex");
        let p = parse_profile(
            &json!({"uuid": "069a79f4-44e9-4726-a5be-fca90e38aaf5", "username": "Ely_User"}),
        )
        .unwrap();
        assert_eq!(p.name, "Ely_User");
    }

    #[test]
    fn profile_rejects_bad_values() {
        assert!(parse_profile(&json!({"uuid": "abc", "username": "Alex"})).is_err());
        assert!(
            parse_profile(&json!({"uuid": "069a79f444e94726a5befca90e38aaf5", "username": "ab"}))
                .is_err()
        );
        assert!(
            parse_profile(
                &json!({"uuid": "069a79f444e94726a5befca90e38aaf5", "username": "bad name"})
            )
            .is_err()
        );
    }

    #[test]
    fn client_id_prefers_config_then_env_then_builtin() {
        assert_eq!(
            resolve_client_id(Some(" cfg "), Some("env"), "built").as_deref(),
            Some("cfg")
        );
        assert_eq!(
            resolve_client_id(Some("  "), Some("env"), "built").as_deref(),
            Some("env")
        );
        assert_eq!(
            resolve_client_id(None, None, "built").as_deref(),
            Some("built")
        );
        assert_eq!(resolve_client_id(None, None, "  "), None);
    }

    #[test]
    fn session_json_is_elyby_and_has_no_refresh_token() {
        let account = StoredAccount {
            profile: Profile {
                uuid: "069a79f444e94726a5befca90e38aaf5".into(),
                name: "Alex".into(),
            },
            access_token: "secret-access".into(),
            refresh_token: Some("secret-refresh".into()),
            expires_at: now_unix() + 3600,
        };
        let json: Value = serde_json::from_str(&session_json(&account)).unwrap();
        assert_eq!(json["user_type"], "elyby");
        assert_eq!(json["name"], "Alex");
        assert_eq!(json["access_token"], "secret-access");
        assert!(json.get("refresh_token").is_none());
        let debug = format!("{account:?}");
        assert!(!debug.contains("secret-access"));
        assert!(!debug.contains("secret-refresh"));
    }

    #[test]
    fn device_code_interval_is_bounded() {
        assert_eq!(bounded_interval(0), 1);
        assert_eq!(bounded_interval(500), 60);
    }
}
