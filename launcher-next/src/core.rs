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
pub fn versions_dir() -> PathBuf {
    root().join("versions")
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
    let mut data = Vec::new();
    ureq::get(url)
        .set("User-Agent", "horizon-next")
        .timeout(std::time::Duration::from_secs(30))
        .call()?
        .into_reader()
        .take(1 << 26)
        .read_to_end(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
fn text(v: &Value) -> R<&str> {
    v.as_str().ok_or_else(|| "Dữ liệu thiếu trường".into())
}
pub fn sha256_hex(data: &[u8]) -> String {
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
    let digest = std::str::from_utf8(sums)?
        .lines()
        .find_map(|l| {
            l.split_once("  ")
                .filter(|(_, n)| *n == ASSET)
                .map(|(d, _)| d.to_ascii_lowercase())
        })
        .ok_or("SHA256SUMS thiếu file Windows")?;
    if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("SHA256SUMS có SHA-256 không hợp lệ".into());
    }
    Ok(digest)
}

pub fn unzip(data: &[u8], to: &Path) -> R<()> {
    // `extract` rejects entries that would land outside `to`.
    zip::ZipArchive::new(std::io::Cursor::new(data))?.extract(to)?;
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Channel {
    pub digest: String,
    pub name: String,
}

fn release_name() -> Option<String> {
    let v = json_at("https://api.github.com/repos/GhastlyVN/horizon/releases/tags/elyby-nightly").ok()?;
    v["name"].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The newest signed Nightly: what it is called and the SHA-256 of its Windows zip.
pub fn channel() -> R<Channel> {
    let sums = fetch(&format!("{CHANNEL}SHA256SUMS"))?;
    let sig = fetch(&format!("{CHANNEL}SHA256SUMS.sig"))?;
    let digest = signed_digest(&sums, std::str::from_utf8(&sig)?)?;
    Ok(Channel {
        digest,
        name: release_name().unwrap_or_else(|| "Ely.by Nightly".into()),
    })
}

pub fn nightly_installed(digest: &str) -> bool {
    digest.len() >= 16
        && versions_dir()
            .join(&digest[..16])
            .join(".complete")
            .is_file()
}

fn install_channel(ch: &Channel) -> R<PathBuf> {
    let base = versions_dir();
    fs::create_dir_all(&base)?;
    let short = &ch.digest[..16];
    let folder = base.join(short);
    let game = folder.join("horizon-windows-x64");
    if !folder.join(".complete").exists() {
        let data = fetch(&format!("{CHANNEL}{ASSET}"))?;
        if sha256_hex(&data) != ch.digest {
            return Err("File tải về sai SHA-256".into());
        }
        let staging = base.join(format!(".{short}.part"));
        let _ = fs::remove_dir_all(&staging);
        unzip(&data, &staging)?;
        if !staging.join("horizon-windows-x64").join("horizon-client.exe").is_file() {
            let _ = fs::remove_dir_all(&staging);
            return Err("Bản tải về thiếu horizon-client.exe".into());
        }
        fs::write(staging.join(".complete"), "")?;
        let _ = fs::remove_dir_all(&folder);
        fs::rename(&staging, &folder)?;
    }
    if !game.join("horizon-client.exe").is_file() {
        return Err("Bản cài đặt thiếu horizon-client.exe".into());
    }
    let _ = fs::write(folder.join("version.txt"), &ch.name);
    Ok(game)
}

/// Downloads the signed Nightly if needed and returns its game folder.
pub fn install() -> R<PathBuf> {
    let ch = channel()?;
    install_channel(&ch)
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

#[allow(clippy::too_many_arguments)]
pub fn play(
    game: &Path,
    profile: &Path,
    home: Option<&Path>,
    session: &Value,
    level: u8,
    memory_mb: u32,
    server: Option<&str>,
) -> R<()> {
    fs::create_dir_all(profile)?;
    let options = profile.join("options.txt");
    if level > 0 {
        fs::write(
            &options,
            optimize(&fs::read_to_string(&options).unwrap_or_default(), level),
        )?;
    }
    let mut command = Command::new(game.join("horizon-client.exe"));
    command.arg("--game-dir").arg(profile).arg("--session-stdin");
    if let Some(home) = home {
        command.arg("--home").arg(home);
    }
    if let Some(server) = server {
        command.arg("--quickPlayMultiplayer").arg(server);
    }
    command.current_dir(game).stdin(Stdio::piped());
    // AI/agent control is opt-in in the game (`--control`): never pass it, and drop its socket variable.
    command.env_remove("HORIZON_CONTROL");
    if memory_mb > 0 {
        command.env("HORIZON_MEMORY_LIMIT_MB", memory_mb.to_string());
    }
    #[cfg(windows)]
    if level > 0 {
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x8000);
    } // above normal priority
    let mut child = command.spawn()?;
    let mut stdin = child.stdin.take().ok_or("Không mở được stdin")?;
    stdin.write_all(session.to_string().as_bytes())?;
    drop(stdin);
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub name: String,
    pub label: String,
    pub game: PathBuf,
    pub native: bool,
}

fn client_in(dir: &Path) -> Option<PathBuf> {
    if dir.join("horizon-client.exe").is_file() {
        return Some(dir.to_path_buf());
    }
    let nested = dir.join("horizon-windows-x64");
    nested.join("horizon-client.exe").is_file().then_some(nested)
}

fn versions_in(base: &Path) -> Vec<Version> {
    let mut found: Vec<Version> = fs::read_dir(base)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let dir = e.path();
            let name = e.file_name().into_string().ok()?;
            if !dir.is_dir() || !plain_name(&name) {
                return None;
            }
            let game = client_in(&dir)?;
            let native = name.starts_with("native-");
            let label = if native {
                name.clone()
            } else {
                fs::read_to_string(dir.join("version.txt"))
                    .ok()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("Nightly · {}", &name[..name.len().min(8)]))
            };
            Some(Version {
                name,
                label,
                game,
                native,
            })
        })
        .collect();
    found.sort_by(|a, b| b.native.cmp(&a.native).then_with(|| a.label.cmp(&b.label)));
    found
}

/// Installed versions: native mod builds and Nightly folders that have a game client.
pub fn versions() -> Vec<Version> {
    versions_in(&versions_dir())
}

/// The game folder of the selected version ("" means the signed Nightly channel).
pub fn resolve_game(selected: &str) -> R<PathBuf> {
    if selected.is_empty() {
        return install();
    }
    if !plain_name(selected) {
        return Err("Tên phiên bản không hợp lệ".into());
    }
    let dir = versions_dir().join(selected);
    client_in(&dir).ok_or_else(|| format!("Không tìm thấy phiên bản {selected}").into())
}

pub fn remove_version(name: &str) -> R<()> {
    if name.is_empty() || !plain_name(name) {
        return Err("Tên phiên bản không hợp lệ".into());
    }
    let dir = versions_dir().join(name);
    if !dir.is_dir() {
        return Err(format!("Không có phiên bản {name}").into());
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

pub fn catalog() -> R<Vec<Value>> {
    let index = json_at("https://horizon-rust.github.io/horizon-mods/index.json")?;
    if let Some(schema) = index["schema"].as_u64() {
        if schema > 1 {
            return Err("Danh mục mod dùng định dạng mới hơn; hãy cập nhật launcher".into());
        }
    }
    Ok(index["projects"]
        .as_array()
        .ok_or("Chỉ mục mod lỗi")?
        .iter()
        .filter(|p| p["kind"].as_str() == Some("modpack") || folder_for(&p["kind"]).is_some())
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

pub fn latest_version(project: &Value) -> R<&Value> {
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Record {
    file: String,
    version: String,
    sha256: String,
}

fn record_of(v: &Value) -> Record {
    match v {
        // Older addons.json stored just the installed file name.
        Value::String(name) => Record {
            file: name.clone(),
            ..Default::default()
        },
        _ => Record {
            file: v["file"].as_str().unwrap_or_default().to_owned(),
            version: v["version"].as_str().unwrap_or_default().to_owned(),
            sha256: v["sha256"].as_str().unwrap_or_default().to_owned(),
        },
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
fn mods_list_key(id: &str) -> String {
    format!("mod.{id}")
}

fn read_mods_list(home: &Path) -> String {
    fs::read_to_string(home.join(MODS_LIST)).unwrap_or_default()
}

fn is_mod_enabled_in_home(home: &Path, id: &str) -> bool {
    let key = mods_list_key(id);
    read_mods_list(home)
        .lines()
        .filter_map(|l| l.split_once(':'))
        .any(|(k, v)| k.trim() == key && v.trim() == "true")
}

/// Turns mod `id` on or off in `horizon-mods.txt` inside `home`, keeping every other line.
pub fn set_mod_enabled_in_home(home: &Path, id: &str, on: bool) -> R<()> {
    fs::create_dir_all(home)?;
    let path = home.join(MODS_LIST);
    let text = read_mods_list(home);
    let key = mods_list_key(id);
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

fn set_mod_enabled_in(base: &Path, id: &str, on: bool) -> R<()> {
    set_mod_enabled_in_home(&base.join("game"), id, on)
}

pub fn set_mod_enabled(id: &str, on: bool) -> R<()> {
    if !plain_id(id) {
        return Err("Mã mod không hợp lệ".into());
    }
    set_mod_enabled_in(&root(), id, on)
}

fn record_install(
    base: &Path,
    kind: &str,
    id: &str,
    name: &str,
    version: &str,
    sha256: &str,
) -> R<()> {
    let folder = folder_name(kind).ok_or("Loại không hỗ trợ")?;
    let mut addons = load_addons(base);
    let key = format!("{kind}:{id}");
    if let Some(old) = addons.get(&key).map(record_of) {
        if !old.file.is_empty() && old.file != name && plain_name(&old.file) {
            let _ = fs::remove_file(base.join("game").join(folder).join(old.file));
        }
    }
    addons.insert(
        key,
        json!({"file": name, "version": version, "sha256": sha256}),
    );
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
    let expected = text(&file["sha256"])?;
    let data = fetch(text(&file["url"])?)?;
    if sha256_hex(&data) != expected {
        return Err("Add-on sai SHA-256".into());
    }
    let dir = game_dir().join(folder);
    fs::create_dir_all(&dir)?;
    let tmp = dir.join(format!(".{name}.part"));
    fs::write(&tmp, &data)?;
    fs::rename(&tmp, dir.join(&name))?;
    record_install(
        &root(),
        kind,
        id,
        &name,
        version["version"].as_str().unwrap_or_default(),
        expected,
    )?;
    Ok(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addon {
    pub kind: &'static str,
    pub folder: &'static str,
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
}

fn installed_in(base: &Path) -> Vec<Addon> {
    let addons = load_addons(base);
    let records: Vec<(&str, Record)> = addons.iter().map(|(k, v)| (k.as_str(), record_of(v))).collect();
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
            if !path.is_file() || !plain_name(name) {
                continue;
            }
            let hit = records.iter().find(|(key, r)| {
                key.split_once(':')
                    .is_some_and(|(k, id)| k == kind && !id.is_empty())
                    && r.file == name
            });
            let id = hit
                .map(|(key, _)| key_id(key).to_owned())
                .filter(|id| plain_id(id))
                .unwrap_or_else(|| name.strip_suffix(".hmod").unwrap_or(name).to_owned());
            let version = hit.map(|(_, r)| r.version.clone()).unwrap_or_default();
            let enabled = kind != "mod" || is_mod_enabled_in_home(&base.join("game"), &id);
            found.push(Addon {
                kind,
                folder,
                id,
                name: name.to_owned(),
                version,
                enabled,
            });
        }
    }
    found.sort_by(|a, b| a.kind.cmp(b.kind).then_with(|| a.name.cmp(&b.name)));
    found
}

fn key_id(key: &str) -> &str {
    key.split_once(':').map(|(_, id)| id).unwrap_or_default()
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
        !(key.split_once(':').is_some_and(|(k, _)| k == kind) && record_of(file).file == name)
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
        record_install(&base, "mod", "m", "m.hmod", "1.0", "aa").unwrap();
        let list = fs::read_to_string(base.join("game").join("horizon-mods.txt")).unwrap();
        assert!(list.contains("mod.m:true"));

        fs::write(packs.join("pack-1.zip"), b"old").unwrap();
        record_install(&base, "resourcepack", "pack", "pack-1.zip", "1.0", "aa").unwrap();
        fs::write(packs.join("pack-2.zip"), b"new").unwrap();
        record_install(&base, "resourcepack", "pack", "pack-2.zip", "2.0", "bb").unwrap();
        assert!(!packs.join("pack-1.zip").exists());
        assert!(packs.join("pack-2.zip").exists());
        let list = installed_in(&base);
        let pack = list.iter().find(|a| a.name == "pack-2.zip").unwrap();
        assert_eq!(pack.id, "pack");
        assert_eq!(pack.version, "2.0");
        let m = list.iter().find(|a| a.name == "m.hmod").unwrap();
        assert!(m.enabled && m.version == "1.0");
        assert_eq!(list.len(), 2);

        remove_content_in(&base, "resourcepacks", "pack-2.zip").unwrap();
        assert!(!packs.join("pack-2.zip").exists());
        assert!(!load_addons(&base).contains_key("resourcepack:pack"));
        remove_content_in(&base, "horizon-mods", "m.hmod").unwrap();
        let list = fs::read_to_string(base.join("game").join("horizon-mods.txt")).unwrap();
        assert!(!list.contains("mod.m"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_addons_and_manual_mods_are_understood() {
        let base = temp("legacy");
        let dir = base.join("game").join("horizon-mods");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("old.hmod"), b"x").unwrap();
        fs::write(dir.join("manual.hmod"), b"y").unwrap();
        fs::write(base.join(ADDONS), r#"{"mod:old": "old.hmod"}"#).unwrap();
        let list = installed_in(&base);
        let old = list.iter().find(|a| a.name == "old.hmod").unwrap();
        assert_eq!((old.id.as_str(), old.version.as_str()), ("old", ""));
        assert!(!old.enabled);
        let manual = list.iter().find(|a| a.name == "manual.hmod").unwrap();
        assert_eq!(manual.id, "manual");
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
    fn versions_are_found_in_both_layouts() {
        let base = temp("versions");
        let nightly = base.join("0123456789abcdef");
        fs::create_dir_all(nightly.join("horizon-windows-x64")).unwrap();
        fs::write(nightly.join("horizon-windows-x64").join("horizon-client.exe"), b"x").unwrap();
        fs::write(nightly.join("version.txt"), "Nightly · test").unwrap();
        let native = base.join("native-abc1234-deadbeefcafe");
        fs::create_dir_all(&native).unwrap();
        fs::write(native.join("horizon-client.exe"), b"x").unwrap();
        fs::create_dir_all(base.join("junk")).unwrap();
        let found = versions_in(&base);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "native-abc1234-deadbeefcafe");
        assert!(found[0].native);
        assert_eq!(found[1].label, "Nightly · test");
        assert_eq!(found[1].game, nightly.join("horizon-windows-x64"));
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
