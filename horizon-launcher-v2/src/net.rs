use base64::Engine;
use base64::engine::general_purpose::STANDARD as B64;
use blake2::Blake2b512;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::de::DeserializeOwned;
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

pub const CANCELLED: &str = "Đã hủy.";
pub const USER_AGENT: &str = concat!("horizon-launcher-v2/", env!("CARGO_PKG_VERSION"));

/// Public keys Horizon signs release checksums with (crates/horizon-release-sign/release-keys.txt).
pub const RELEASE_KEYS: [&str; 2] = [
    "MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=",
    "9Cc/GAOZsMlocIwykn4s/JxLAuzLkRU84pArMGuSbk4=",
];

pub fn agent(proxy: &str) -> Result<ureq::Agent, String> {
    let mut builder = ureq::AgentBuilder::new()
        .user_agent(USER_AGENT)
        .timeout_connect(Duration::from_secs(15))
        .timeout_read(Duration::from_secs(45))
        .timeout_write(Duration::from_secs(30));
    let proxy = proxy.trim();
    if !proxy.is_empty() {
        let p = ureq::Proxy::new(proxy).map_err(|e| format!("Proxy không hợp lệ: {e}"))?;
        builder = builder.proxy(p);
    }
    Ok(builder.build())
}

fn body_message(body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
        for key in ["message", "error_description", "error", "detail"] {
            if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
                if !s.trim().is_empty() {
                    return crate::util::short(s.trim(), 220);
                }
            }
        }
    }
    crate::util::short(text.trim(), 220)
}

fn check_https(url: &str) -> Result<(), String> {
    if url.starts_with("https://") {
        Ok(())
    } else {
        Err("Chỉ tải qua HTTPS.".into())
    }
}

/// GET a small resource (capped at `limit` bytes) and return its body.
pub fn fetch_bytes(agent: &ureq::Agent, url: &str, limit: usize) -> Result<Vec<u8>, String> {
    check_https(url)?;
    let response = agent.get(url).call().map_err(|e| match e {
        ureq::Error::Status(code, resp) => {
            let mut body = Vec::new();
            let _ = resp.into_reader().take(16 * 1024).read_to_end(&mut body);
            let msg = body_message(&body);
            if code == 403 && msg.to_ascii_lowercase().contains("rate limit") {
                "GitHub đang giới hạn truy cập (rate limit). Thử lại sau ít phút.".to_string()
            } else if msg.is_empty() {
                format!("Máy chủ trả về lỗi HTTP {code}.")
            } else {
                format!("Máy chủ trả về lỗi HTTP {code}: {msg}")
            }
        }
        ureq::Error::Transport(t) => format!("Không kết nối được máy chủ: {t}"),
    })?;
    let mut data = Vec::new();
    response
        .into_reader()
        .take(limit as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|e| format!("Không đọc được dữ liệu: {e}"))?;
    if data.len() > limit {
        return Err("Dữ liệu máy chủ trả về quá lớn.".into());
    }
    Ok(data)
}

pub fn fetch_json<T: DeserializeOwned>(
    agent: &ureq::Agent,
    url: &str,
    limit: usize,
) -> Result<T, String> {
    let bytes = fetch_bytes(agent, url, limit)?;
    serde_json::from_slice(&bytes).map_err(|e| format!("Dữ liệu JSON không hợp lệ: {e}"))
}

/// Downloads `url` to `dest` through a `.part` file, then calls `verify` on it.
/// Only a verified file is renamed into place; failures and cancels remove the partial file.
pub fn download_verified(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    max_bytes: u64,
    progress: &mut dyn FnMut(Option<f32>),
    cancel: &dyn Fn() -> bool,
    verify: &dyn Fn(&Path) -> Result<(), String>,
) -> Result<u64, String> {
    check_https(url)?;
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("Không tạo được {}: {e}", parent.display()))?;
    }
    let part = dest.with_file_name(format!(
        "{}.part",
        dest.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("download")
    ));
    let result = (|| -> Result<u64, String> {
        let response = agent.get(url).call().map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("Máy chủ trả về lỗi HTTP {code}."),
            ureq::Error::Transport(t) => format!("Không kết nối được máy chủ: {t}"),
        })?;
        let total = response
            .header("Content-Length")
            .and_then(|v| v.trim().parse::<u64>().ok());
        let mut reader = response.into_reader();
        let mut file =
            File::create(&part).map_err(|e| format!("Không tạo được tệp tải về: {e}"))?;
        let mut buf = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        progress(Some(0.0));
        loop {
            if cancel() {
                return Err(CANCELLED.into());
            }
            let read = reader
                .read(&mut buf)
                .map_err(|e| format!("Mất kết nối khi đang tải: {e}"))?;
            if read == 0 {
                break;
            }
            written = written.saturating_add(read as u64);
            if written > max_bytes {
                return Err("Tệp tải về lớn hơn giới hạn cho phép.".into());
            }
            file.write_all(&buf[..read])
                .map_err(|e| format!("Không ghi được tệp tải về: {e}"))?;
            if let Some(total) = total.filter(|t| *t > 0) {
                progress(Some((written as f32 / total as f32).min(1.0)));
            }
        }
        file.sync_all()
            .map_err(|e| format!("Không ghi được tệp tải về: {e}"))?;
        drop(file);
        if cancel() {
            return Err(CANCELLED.into());
        }
        if let Some(total) = total {
            if written != total {
                return Err(format!(
                    "Tải về chưa đủ ({written}/{total} byte). Hãy thử lại."
                ));
            }
        }
        verify(&part)?;
        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        fs::rename(&part, dest).map_err(|e| format!("Không lưu được tệp tải về: {e}"))?;
        progress(Some(1.0));
        Ok(written)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn sha1_hex(data: &[u8]) -> String {
    hex(&Sha1::digest(data))
}

pub fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

pub fn sha1_file(path: &Path) -> Result<String, String> {
    let mut file =
        File::open(path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 128 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

/// True when any non-empty signature line verifies with one of the base64 Ed25519 keys.
pub fn trusted_signature(message: &[u8], signature: &str, keys: &[&str]) -> bool {
    let verifying: Vec<VerifyingKey> = keys
        .iter()
        .filter_map(|k| {
            let bytes: [u8; 32] = B64.decode(k.trim()).ok()?.try_into().ok()?;
            VerifyingKey::from_bytes(&bytes).ok()
        })
        .collect();
    if verifying.is_empty() {
        return false;
    }
    signature
        .lines()
        .filter(|l| !l.trim().is_empty())
        .any(|line| {
            let Ok(bytes) = B64.decode(line.trim()) else {
                return false;
            };
            let Ok(sig) = Signature::from_slice(&bytes) else {
                return false;
            };
            verifying
                .iter()
                .any(|key| key.verify_strict(message, &sig).is_ok())
        })
}

/// Verifies `SHA256SUMS` with `SHA256SUMS.sig` for a release tag and returns the digest of `asset`.
pub fn signed_checksum(
    tag: &str,
    sums: &[u8],
    signature: &str,
    asset: &str,
    keys: &[&str],
) -> Result<String, String> {
    let mut message = format!("horizon release {tag}\n").into_bytes();
    message.extend_from_slice(sums);
    if !trusted_signature(&message, signature, keys) {
        return Err("Chữ ký SHA256SUMS không khớp với khóa tin cậy của Horizon.".into());
    }
    let text = std::str::from_utf8(sums).map_err(|_| "SHA256SUMS không phải UTF-8.")?;
    let digest = text
        .lines()
        .find_map(|line| {
            let (digest, name) = line.split_once("  ")?;
            (name.trim() == asset).then(|| digest.trim().to_ascii_lowercase())
        })
        .ok_or_else(|| format!("SHA256SUMS không có {asset}."))?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("SHA256SUMS chứa SHA-256 không hợp lệ.".into());
    }
    Ok(digest)
}

/// Verifies the primary signature of a minisign file (prehashed "ED" and legacy "Ed").
/// The trusted comment's secondary signature is not needed for file authenticity.
pub fn verify_minisign(content: &[u8], signature_text: &str, key_b64: &str) -> Result<(), String> {
    let key = B64
        .decode(key_b64.trim())
        .map_err(|_| "Khóa minisign không hợp lệ.".to_string())?;
    if key.len() != 42 || key[0] != b'E' || !matches!(key[1], b'D' | b'd') {
        return Err("Khóa minisign không đúng định dạng.".into());
    }
    let key_id = &key[2..10];
    let pubkey: [u8; 32] = key[10..42]
        .try_into()
        .map_err(|_| "Khóa minisign không hợp lệ.")?;
    let verifying = VerifyingKey::from_bytes(&pubkey).map_err(|_| "Khóa minisign không hợp lệ.")?;
    let sig_line = signature_text
        .lines()
        .map(str::trim)
        .filter(|l| {
            !l.is_empty()
                && !l.starts_with("untrusted comment:")
                && !l.starts_with("trusted comment:")
        })
        .next()
        .ok_or_else(|| "Thiếu chữ ký minisign.".to_string())?;
    let blob = B64
        .decode(sig_line)
        .map_err(|_| "Chữ ký minisign không hợp lệ.".to_string())?;
    if blob.len() != 74 || blob[0] != b'E' || !matches!(blob[1], b'D' | b'd') {
        return Err("Chữ ký minisign không đúng định dạng.".into());
    }
    if &blob[2..10] != key_id {
        return Err("Chữ ký minisign được tạo bởi khóa khác.".into());
    }
    let sig = Signature::from_slice(&blob[10..74]).map_err(|_| "Chữ ký minisign không hợp lệ.")?;
    let prehashed = blob[1] == b'D';
    let digest = Blake2b512::digest(content);
    let message: &[u8] = if prehashed { &digest } else { content };
    verifying
        .verify_strict(message, &sig)
        .map_err(|_| "Chữ ký minisign không khớp với nội dung tệp.".to_string())
}

/// A plain file name safe to join to a folder: no separators, no "..", ASCII only.
pub fn plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 160
        && !name.starts_with('.')
        && !name.contains("..")
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
}

/// IDs used as folder names: lowercase ASCII letters, digits, '-' and '_'.
pub fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// Index files must come from a GitHub release of the registry or of the project's own repository.
pub fn allowed_index_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://github.com/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    if parts.len() != 6 || parts[2] != "releases" || parts[3] != "download" {
        return false;
    }
    parts
        .iter()
        .all(|p| !p.is_empty() && *p != "." && *p != ".." && !p.contains('?') && !p.contains('#'))
}

pub fn url_encode(text: &str) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn sample_key() -> (SigningKey, String) {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let mut key = vec![b'E', b'D', 1, 2, 3, 4, 5, 6, 7, 8];
        key.extend_from_slice(signing.verifying_key().as_bytes());
        (signing, B64.encode(key))
    }

    fn release_key() -> (SigningKey, String) {
        let signing = SigningKey::from_bytes(&[7u8; 32]);
        let key = B64.encode(signing.verifying_key().as_bytes());
        (signing, key)
    }

    #[test]
    fn signed_checksum_accepts_good_signature_and_rejects_tampering() {
        let (signing, key) = release_key();
        let digest = "ab".repeat(32);
        let sums = format!("aabbcc  foo.zip\n{digest}  horizon-windows-x64.zip\n").into_bytes();
        let mut message = b"horizon release elyby-nightly\n".to_vec();
        message.extend_from_slice(&sums);
        let sig = B64.encode(signing.sign(&message).to_bytes());
        assert_eq!(
            signed_checksum(
                "elyby-nightly",
                &sums,
                &sig,
                "horizon-windows-x64.zip",
                &[key.as_str()]
            )
            .unwrap(),
            digest
        );
        assert!(
            signed_checksum(
                "other-tag",
                &sums,
                &sig,
                "horizon-windows-x64.zip",
                &[key.as_str()]
            )
            .is_err()
        );
        let mut bad = sums.clone();
        bad.push(b'x');
        assert!(
            signed_checksum(
                "elyby-nightly",
                &bad,
                &sig,
                "horizon-windows-x64.zip",
                &[key.as_str()]
            )
            .is_err()
        );
    }

    #[test]
    fn signed_checksum_requires_valid_hex() {
        let (signing, key) = release_key();
        let sums = b"nothex  horizon-windows-x64.zip\n";
        let mut message = b"horizon release tag\n".to_vec();
        message.extend_from_slice(sums);
        let sig = B64.encode(signing.sign(&message).to_bytes());
        assert!(
            signed_checksum(
                "tag",
                sums,
                &sig,
                "horizon-windows-x64.zip",
                &[key.as_str()]
            )
            .is_err()
        );
    }

    #[test]
    fn minisign_prehashed_round_trip() {
        let (signing, key_b64) = sample_key();
        let content = b"hello horizon";
        let digest = Blake2b512::digest(content);
        let sig = signing.sign(&digest);
        let mut blob = vec![b'E', b'D', 1, 2, 3, 4, 5, 6, 7, 8];
        blob.extend_from_slice(&sig.to_bytes());
        let text = format!(
            "untrusted comment: signature from test key\n{}\ntrusted comment: test\nAAAA\n",
            B64.encode(&blob)
        );
        verify_minisign(content, &text, &key_b64).unwrap();
        assert!(verify_minisign(b"tampered", &text, &key_b64).is_err());
    }

    #[test]
    fn minisign_legacy_round_trip() {
        let (signing, key_b64) = sample_key();
        let content = b"legacy content";
        let sig = signing.sign(content);
        let mut blob = vec![b'E', b'd', 1, 2, 3, 4, 5, 6, 7, 8];
        blob.extend_from_slice(&sig.to_bytes());
        let text = format!(
            "untrusted comment: x\n{}\ntrusted comment: y\nAAAA\n",
            B64.encode(&blob)
        );
        verify_minisign(content, &text, &key_b64).unwrap();
    }

    #[test]
    fn plain_names_reject_traversal() {
        assert!(plain_file_name("coords_hud-0.1.0.hmod"));
        assert!(!plain_file_name("../evil.hmod"));
        assert!(!plain_file_name("a/b.hmod"));
        assert!(!plain_file_name(".hidden"));
        assert!(!plain_file_name("has space.zip"));
        assert!(plain_id("nightly-2026-12-29-fbf1ec3"));
        assert!(!plain_id("Nightly"));
        assert!(!plain_id("../x"));
    }

    #[test]
    fn index_urls_are_restricted() {
        assert!(allowed_index_url(
            "https://github.com/horizon-rust/horizon-mods/releases/download/additional_lights-3.1.5/additional_lights.hmod"
        ));
        assert!(allowed_index_url(
            "https://github.com/a/b/releases/download/v1/file.zip"
        ));
        assert!(!allowed_index_url(
            "http://github.com/a/b/releases/download/v1/file.zip"
        ));
        assert!(!allowed_index_url("https://github.com/a/b/archive/v1.zip"));
        assert!(!allowed_index_url(
            "https://github.com/a/b/releases/download/v1/../../x"
        ));
        assert!(!allowed_index_url(
            "https://evil.example/a/b/releases/download/v1/file.zip"
        ));
    }
}
