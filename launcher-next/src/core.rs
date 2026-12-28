use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

pub type R<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
const CHANNEL: &str = "https://github.com/GhastlyVN/horizon/releases/download/elyby-nightly/";
const ASSET: &str = "horizon-windows-x64.zip";
const KEYS: [&str; 2] = [
    "MU4oiIQcCxkZvbwSjjXs7SySCuM6ywRQ3nGaJYZG0gw=",
    "9Cc/GAOZsMlocIwykn4s/JxLAuzLkRU84pArMGuSbk4=",
];

pub fn root() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into())
        .join("HorizonNext")
}
pub fn game_dir() -> PathBuf {
    root().join("game")
}

pub fn fetch(url: &str) -> R<Vec<u8>> {
    if !url.starts_with("https://") {
        return Err("Chỉ tải qua HTTPS".into());
    }
    let mut data = Vec::new();
    ureq::get(url)
        .set("User-Agent", "horizon-next")
        .call()?
        .into_reader()
        .take(1 << 30)
        .read_to_end(&mut data)?;
    Ok(data)
}
fn json_at(url: &str) -> R<Value> {
    Ok(serde_json::from_slice(&fetch(url)?)?)
}
fn text(v: &Value) -> R<&str> {
    v.as_str().ok_or_else(|| "Dữ liệu thiếu trường".into())
}
fn sha256(data: &[u8]) -> String {
    Sha256::digest(data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The zip's SHA-256, only if a trusted key signed this checksum list.
pub fn signed_digest(sums: &[u8], signature: &str) -> R<String> {
    let signature = Signature::from_slice(&B64.decode(signature.trim())?)?;
    let message = [b"horizon release elyby-nightly\n", sums].concat();
    let trusted = KEYS.iter().any(|k| {
        let Ok(Ok(bytes)) = B64.decode(k).map(<[u8; 32]>::try_from) else {
            return false;
        };
        VerifyingKey::from_bytes(&bytes)
            .is_ok_and(|key| key.verify_strict(&message, &signature).is_ok())
    });
    if !trusted {
        return Err("Chữ ký bản Nightly không hợp lệ".into());
    }
    std::str::from_utf8(sums)?
        .lines()
        .find_map(|l| {
            l.split_once("  ")
                .filter(|(_, n)| *n == ASSET)
                .map(|(d, _)| d.to_owned())
        })
        .ok_or_else(|| "SHA256SUMS thiếu file Windows".into())
}

fn unzip(data: &[u8], to: &Path) -> R<()> {
    // `extract` rejects entries that would land outside `to`.
    zip::ZipArchive::new(std::io::Cursor::new(data))?.extract(to)?;
    Ok(())
}

pub fn install() -> R<PathBuf> {
    let sums = fetch(&format!("{CHANNEL}SHA256SUMS"))?;
    let digest = signed_digest(
        &sums,
        std::str::from_utf8(&fetch(&format!("{CHANNEL}SHA256SUMS.sig"))?)?,
    )?;
    let folder = root().join("versions").join(&digest[..16]);
    if !folder.join(".complete").exists() {
        let data = fetch(&format!("{CHANNEL}{ASSET}"))?;
        if sha256(&data) != digest {
            return Err("File tải về sai SHA-256".into());
        }
        let _ = fs::remove_dir_all(&folder);
        unzip(&data, &folder)?;
        fs::write(folder.join(".complete"), "")?;
    }
    Ok(folder.join("horizon-windows-x64"))
}

/// Builds resources from the player's own Minecraft, once per version.
pub fn prepare(game: &Path, minecraft: &str) -> R<()> {
    if game.join(".prepared").exists() {
        return Ok(());
    }
    let play = fs::read_to_string(game.join("PLAY.txt"))?;
    let version = play
        .split("Java Edition ")
        .nth(1)
        .and_then(|s| s.split([',', ' ', '\n']).next())
        .ok_or("Không đọc được phiên bản game")?;
    let manifest = json_at("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")?;
    let entry = manifest["versions"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["id"] == version))
        .ok_or("Mojang không có phiên bản này")?;
    let server = json_at(text(&entry["url"])?)?["downloads"]["server"].clone();
    let data = fetch(text(&server["url"])?)?;
    let hash: String = sha1::Sha1::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    if hash != text(&server["sha1"])? {
        return Err("server.jar sai SHA-1".into());
    }
    fs::write(game.join("server.jar"), data)?;
    let extra: Vec<&str> = if minecraft.is_empty() {
        vec![]
    } else {
        vec!["--minecraft-dir", minecraft]
    };
    let tool = game.join("horizon-prepare.exe");
    if !Command::new(&tool)
        .args(["--prepare", "--server-jar", "server.jar"])
        .args(&extra)
        .current_dir(game)
        .status()?
        .success()
    {
        return Err("horizon-prepare thất bại".into());
    }
    let _ = Command::new(&tool)
        .arg("sounds")
        .args(&extra)
        .current_dir(game)
        .status();
    fs::write(game.join(".prepared"), "")?;
    Ok(())
}

pub fn ely_login(user: &str, password: &str) -> R<Value> {
    let token = format!("horizon-next-{}", std::process::id());
    let reply: Value = ureq::post("https://authserver.ely.by/auth/authenticate")
        .send_json(json!({"username": user, "password": password, "clientToken": token}))?
        .into_json()?;
    Ok(
        json!({"name": reply["selectedProfile"]["name"], "uuid": reply["selectedProfile"]["id"],
              "access_token": reply["accessToken"], "user_type": "elyby"}),
    )
}

/// Rewrites only the performance keys of options.txt.
pub fn optimize(options: &str, level: u8) -> String {
    let (view, fps, fancy) = match level {
        1 => ("12", "144", "true"),
        2 => ("8", "120", "false"),
        _ => return options.into(),
    };
    let wanted = [
        ("renderDistance", view),
        ("simulationDistance", "6"),
        ("maxFps", fps),
        ("enableVsync", "false"),
        ("entityShadows", fancy),
    ];
    let mut lines: Vec<String> = options
        .lines()
        .filter(|l| !wanted.iter().any(|(k, _)| l.split(':').next() == Some(*k)))
        .map(String::from)
        .collect();
    lines.extend(wanted.iter().map(|(k, v)| format!("{k}:{v}")));
    lines.join("\n") + "\n"
}

pub fn play(game: &Path, session: &Value, level: u8, memory_mb: u32) -> R<()> {
    fs::create_dir_all(game_dir())?;
    let options = game_dir().join("options.txt");
    if level > 0 {
        fs::write(
            &options,
            optimize(&fs::read_to_string(&options).unwrap_or_default(), level),
        )?;
    }
    let mut command = Command::new(game.join("horizon-client.exe"));
    command
        .arg("--game-dir")
        .arg(game_dir())
        .arg("--session-stdin")
        .current_dir(game)
        .stdin(Stdio::piped());
    // AI/agent control is opt-in in the game (`--control`): never pass it, and drop its socket variable.
    command.env_remove("HORIZON_CONTROL");
    if memory_mb > 0 {
        command.env("HORIZON_MEMORY_LIMIT_MB", memory_mb.to_string());
    }
    #[cfg(windows)]
    if level > 0 {
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x8000);
    } // above normal priority
    command
        .spawn()?
        .stdin
        .take()
        .ok_or("Không mở được stdin")?
        .write_all(session.to_string().as_bytes())?;
    Ok(())
}

pub fn catalog() -> R<Vec<Value>> {
    let index = json_at("https://horizon-rust.github.io/horizon-mods/index.json")?;
    Ok(index["projects"]
        .as_array()
        .ok_or("Chỉ mục mod lỗi")?
        .iter()
        .filter(|p| folder_for(&p["kind"]).is_some())
        .cloned()
        .collect())
}
fn folder_for(kind: &Value) -> Option<&'static str> {
    match kind.as_str()? {
        "mod" => Some("horizon-mods"),
        "resourcepack" => Some("resourcepacks"),
        "shader" => Some("shaderpacks"),
        _ => None,
    }
}
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])
}

pub fn add_content(project: &Value) -> R<String> {
    let version = project["versions"]
        .as_array()
        .and_then(|v| v.iter().max_by_key(|v| v["published"].as_str()))
        .ok_or("Chưa có bản phát hành")?;
    let file = &version["file"];
    let name = text(&file["name"])?;
    if !plain_name(name) {
        return Err("Tên file không an toàn".into());
    }
    let data = fetch(text(&file["url"])?)?;
    if sha256(&data) != text(&file["sha256"])? {
        return Err("Add-on sai SHA-256".into());
    }
    let folder = game_dir().join(folder_for(&project["kind"]).ok_or("Loại không hỗ trợ")?);
    fs::create_dir_all(&folder)?;
    fs::write(folder.join(name), data)?;
    Ok(name.into())
}

pub fn hmods(folder: &str) -> R<Vec<PathBuf>> {
    let found: Vec<PathBuf> = fs::read_dir(folder)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "hmod") && p.is_file())
        .collect();
    if found.is_empty() {
        return Err("Thư mục không có file .hmod".into());
    }
    Ok(found)
}

/// Local build with the installed Horizon launcher; needs no GitHub account.
pub fn build_local(mods: &str, launcher_cli: &str) -> R<()> {
    let releases = json_at("https://api.github.com/repos/GhastlyVN/horizon/releases?per_page=30")?;
    let tag = releases
        .as_array()
        .and_then(|a| {
            a.iter()
                .filter_map(|r| r["tag_name"].as_str())
                .find(|t| t.starts_with("elyby-nightly-"))
        })
        .ok_or("Không tìm thấy bản Nightly")?
        .to_owned();
    let work = root().join("local-mods");
    let _ = fs::remove_dir_all(&work);
    for path in hmods(mods)? {
        unzip(
            &fs::read(&path)?,
            &work.join(path.file_stem().ok_or("Tên mod lỗi")?),
        )?;
    }
    let done = Command::new(launcher_cli)
        .arg("native-build")
        .arg(&work)
        .args(["--version", &tag, "--trust-native-code"])
        .status()?;
    if done.success() {
        Ok(())
    } else {
        Err("native-build thất bại (xem cửa sổ dòng lệnh)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn optimize_replaces_only_its_keys() {
        let out = optimize("maxFps:30\nlang:vi_vn\n", 2);
        assert!(
            out.contains("lang:vi_vn\n")
                && out.contains("maxFps:120\n")
                && !out.contains("maxFps:30")
        );
        assert_eq!(optimize("a:1", 0), "a:1");
    }
    #[test]
    fn unsafe_names_are_refused() {
        assert!(
            plain_name("a-1.hmod") && !plain_name("../a") && !plain_name("c:x") && !plain_name("")
        );
    }
    #[test]
    #[ignore = "downloads the real Nightly"]
    fn verifies_the_real_channel() {
        let sums = fetch(&format!("{CHANNEL}SHA256SUMS")).unwrap();
        let signature =
            String::from_utf8(fetch(&format!("{CHANNEL}SHA256SUMS.sig")).unwrap()).unwrap();
        assert_eq!(signed_digest(&sums, &signature).unwrap().len(), 64);
        assert!(signed_digest(&[&sums[..], b"x"].concat(), &signature).is_err());
    }
}
