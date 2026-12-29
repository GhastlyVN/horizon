use base64::{Engine, engine::general_purpose::STANDARD as B64};
use ed25519_dalek::{Signature, VerifyingKey};
use serde_json::{Map, Value, json};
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
const ADDONS: &str = "addons.json";
const MODS_LIST: &str = "horizon-mods.txt";
const KINDS: [(&str, &str); 3] = [
    ("mod", "horizon-mods"),
    ("resourcepack", "resourcepacks"),
    ("shader", "shaderpacks"),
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

/// Whether any non-empty signature line was made by one of `keys`.
fn trusted_signature(message: &[u8], signature: &str, keys: &[&str]) -> bool {
    let trusted: Vec<VerifyingKey> = keys
        .iter()
        .filter_map(|k| {
            let bytes: [u8; 32] = B64.decode(k).ok()?.try_into().ok()?;
            VerifyingKey::from_bytes(&bytes).ok()
        })
        .collect();
    signature.lines().any(|line| {
        let Ok(bytes) = B64.decode(line.trim()) else {
            return false;
        };
        let Ok(sig) = Signature::from_slice(&bytes) else {
            return false;
        };
        trusted.iter().any(|key| key.verify_strict(message, &sig).is_ok())
    })
}

/// The zip's SHA-256, only if a trusted key signed this checksum list.
pub fn signed_digest(sums: &[u8], signature: &str) -> R<String> {
    let message = [b"horizon release elyby-nightly\n", sums].concat();
    if !trusted_signature(&message, signature, &KEYS) {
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
fn folder_name(kind: &str) -> Option<&'static str> {
    KINDS.iter().find(|(k, _)| *k == kind).map(|(_, f)| *f)
}
fn folder_for(kind: &Value) -> Option<&'static str> {
    folder_name(kind.as_str()?)
}
fn plain_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', ':'])
}
fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
}

fn latest_version(project: &Value) -> R<&Value> {
    project["versions"]
        .as_array()
        .and_then(|v| v.iter().max_by_key(|v| v["published"].as_str()))
        .ok_or("Chưa có bản phát hành".into())
}

fn install_name(project: &Value, file_name: &str) -> R<String> {
    if project["kind"] == "mod" {
        let id = text(&project["id"])?;
        if !plain_id(id) {
            return Err("Mã mod không an toàn".into());
        }
        Ok(format!("{id}.hmod"))
    } else if plain_name(file_name) {
        Ok(file_name.into())
    } else {
        Err("Tên file không an toàn".into())
    }
}

fn load_addons(base: &Path) -> Map<String, Value> {
    fs::read_to_string(base.join(ADDONS))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}
fn save_addons(base: &Path, addons: &Map<String, Value>) -> R<()> {
    fs::create_dir_all(base)?;
    let tmp = base.join(format!(".{ADDONS}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(addons)?)?;
    fs::rename(&tmp, base.join(ADDONS))?;
    Ok(())
}
fn set_mod_enabled_in(base: &Path, id: &str, on: bool) -> R<()> {
    let dir = base.join("game");
    fs::create_dir_all(&dir)?;
    let path = dir.join(MODS_LIST);
    let text = fs::read_to_string(&path).unwrap_or_default();
    let key = format!("mod.{id}");
    let mut lines: Vec<String> = text
        .lines()
        .filter(|l| l.split_once(':').is_none_or(|(k, _)| k.trim() != key))
        .map(str::to_owned)
        .collect();
    if on {
        lines.push(format!("{key}:true"));
    }
    let mut out = lines.join("\n");
    if !out.is_empty() {
        out.push('\n');
    }
    fs::write(&path, out)?;
    Ok(())
}

fn record_install(base: &Path, kind: &str, id: &str, name: &str) -> R<()> {
    let folder = folder_name(kind).ok_or("Loại không hỗ trợ")?;
    let mut addons = load_addons(base);
    let key = format!("{kind}:{id}");
    if let Some(old) = addons.get(&key).and_then(Value::as_str) {
        if old != name && plain_name(old) {
            let _ = fs::remove_file(base.join("game").join(folder).join(old));
        }
    }
    addons.insert(key, Value::String(name.into()));
    save_addons(base, &addons)?;
    if kind == "mod" {
        set_mod_enabled_in(base, id, true)?;
    }
    Ok(())
}

pub fn add_content(project: &Value) -> R<String> {
    let kind = text(&project["kind"])?;
    let folder = folder_name(kind).ok_or("Loại không hỗ trợ")?;
    let id = text(&project["id"])?;
    if !plain_id(id) {
        return Err("Mã add-on không an toàn".into());
    }
    let version = latest_version(project)?;
    let file = &version["file"];
    let name = install_name(project, text(&file["name"])?)?;
    let data = fetch(text(&file["url"])?)?;
    if sha256(&data) != text(&file["sha256"])? {
        return Err("Add-on sai SHA-256".into());
    }
    let dir = game_dir().join(folder);
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{name}.part"));
    fs::write(&tmp, &data)?;
    fs::rename(&tmp, dir.join(&name))?;
    record_install(&root(), kind, id, &name)?;
    Ok(name)
}

#[derive(Clone)]
pub struct Addon {
    pub kind: &'static str,
    pub folder: &'static str,
    pub name: String,
}

fn installed_in(base: &Path) -> Vec<Addon> {
    let mut found = Vec::new();
    for (kind, folder) in KINDS {
        let Ok(entries) = fs::read_dir(base.join("game").join(folder)) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if path.is_file() && plain_name(name) {
                found.push(Addon {
                    kind,
                    folder,
                    name: name.to_owned(),
                });
            }
        }
    }
    found.sort_by(|a, b| a.kind.cmp(b.kind).then_with(|| a.name.cmp(&b.name)));
    found
}

pub fn installed() -> R<Vec<Addon>> {
    Ok(installed_in(&root()))
}

pub fn remove_content(folder: &str, name: &str) -> R<()> {
    remove_content_in(&root(), folder, name)
}

fn remove_content_in(base: &Path, folder: &str, name: &str) -> R<()> {
    let (kind, folder) = *KINDS
        .iter()
        .find(|(_, f)| *f == folder)
        .ok_or("Loại không hỗ trợ")?;
    if !plain_name(name) {
        return Err("Tên file không an toàn".into());
    }
    match fs::remove_file(base.join("game").join(folder).join(name)) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut addons = load_addons(base);
    let before = addons.len();
    addons.retain(|key, file| {
        !(key.split(':').next() == Some(kind) && file.as_str() == Some(name))
    });
    if addons.len() != before {
        save_addons(base, &addons)?;
    }
    if kind == "mod" {
        let id = name.strip_suffix(".hmod").unwrap_or(name);
        if plain_id(id) {
            set_mod_enabled_in(base, id, false)?;
        }
    }
    Ok(())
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

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("horizon-next-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn accepts_any_valid_signature_line() {
        use ed25519_dalek::{Signer, SigningKey};

        let signer = SigningKey::from_bytes(&[7u8; 32]);
        let other = SigningKey::from_bytes(&[9u8; 32]);
        let message = b"horizon release elyby-nightly\nabc  horizon-windows-x64.zip\n";
        let good = B64.encode(signer.sign(message).to_bytes());
        let bad = B64.encode(other.sign(message).to_bytes());
        let key = B64.encode(signer.verifying_key().to_bytes());
        assert!(trusted_signature(message, &good, &[&key]));
        assert!(trusted_signature(
            message,
            &format!("{bad}\n{good}\n"),
            &[&key]
        ));
        assert!(!trusted_signature(message, &bad, &[&key]));
        assert!(!trusted_signature(b"other", &good, &[&key]));
    }

    #[test]
    fn install_names_are_safe_and_stable() {
        let project = |kind: &str, id: &str| json!({"kind": kind, "id": id});
        assert_eq!(
            install_name(&project("mod", "cool_mod"), "cool_mod-1.0.hmod").unwrap(),
            "cool_mod.hmod"
        );
        assert_eq!(
            install_name(&project("resourcepack", "p"), "p-1.0.zip").unwrap(),
            "p-1.0.zip"
        );
        assert!(install_name(&project("resourcepack", "p"), "../evil.zip").is_err());
        assert!(install_name(&project("mod", "../evil"), "x.hmod").is_err());
    }

    #[test]
    fn updating_removes_the_old_file_and_lists_and_removes_addons() {
        let base = temp("update");
        let mods = base.join("game").join("horizon-mods");
        let packs = base.join("game").join("resourcepacks");
        fs::create_dir_all(&mods).unwrap();
        fs::create_dir_all(&packs).unwrap();
        fs::write(mods.join("m.hmod"), b"old").unwrap();
        record_install(&base, "mod", "m", "m.hmod").unwrap();
        let list = fs::read_to_string(base.join("game").join("horizon-mods.txt")).unwrap();
        assert!(list.contains("mod.m:true"));

        fs::write(packs.join("pack-1.zip"), b"old").unwrap();
        record_install(&base, "resourcepack", "pack", "pack-1.zip").unwrap();
        fs::write(packs.join("pack-2.zip"), b"new").unwrap();
        record_install(&base, "resourcepack", "pack", "pack-2.zip").unwrap();
        assert!(!packs.join("pack-1.zip").exists());
        assert!(packs.join("pack-2.zip").exists());
        let names: Vec<String> = installed_in(&base).into_iter().map(|a| a.name).collect();
        assert!(names.contains(&"pack-2.zip".to_owned()));
        assert!(names.contains(&"m.hmod".to_owned()));

        remove_content_in(&base, "resourcepacks", "pack-2.zip").unwrap();
        assert!(!packs.join("pack-2.zip").exists());
        assert!(!load_addons(&base).contains_key("resourcepack:pack"));
        remove_content_in(&base, "horizon-mods", "m.hmod").unwrap();
        let list = fs::read_to_string(base.join("game").join("horizon-mods.txt")).unwrap();
        assert!(!list.contains("mod.m"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn mods_can_be_turned_off_and_other_lines_kept() {
        let base = temp("modslist");
        let path = base.join("game").join("horizon-mods.txt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "other:1\nmod.m:true\n").unwrap();
        set_mod_enabled_in(&base, "m", false).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "other:1\n");
        set_mod_enabled_in(&base, "m", true).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "other:1\nmod.m:true\n"
        );
        let _ = fs::remove_dir_all(&base);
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
