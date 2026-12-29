//! Registry modpacks (`.hpack`): each installs as its own profile with its mods and overrides.
use crate::core::{self, R};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

pub const MANIFEST: &str = "horizon-modpack.toml";
const RECORD: &str = "pack.json";
const OVERRIDES: &str = "overrides/";
const STORAGE: &str = ".horizon-mod-data";
const SETTINGS: [&str; 3] = ["options.txt", "horizon-graphics.txt", "horizon-extras.txt"];
const MAX_OVERRIDE: u64 = 64 << 20;
const MAX_OVERRIDES: u64 = 256 << 20;

pub fn packs_dir() -> PathBuf {
    core::root().join("packs")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub sha256: String,
    pub mods: Vec<String>,
}

impl PackRecord {
    fn to_json(&self) -> Value {
        json!({
            "id": self.id, "name": self.name, "version": self.version,
            "sha256": self.sha256, "mods": self.mods,
        })
    }

    fn from_json(v: &Value) -> Option<Self> {
        let id = v["id"].as_str()?.to_owned();
        if !valid_pack_id(&id) {
            return None;
        }
        let name = v["name"].as_str()?.to_owned();
        let version = v["version"].as_str()?.to_owned();
        let mods = v["mods"]
            .as_array()?
            .iter()
            .filter_map(|m| m.as_str().map(str::to_owned))
            .collect();
        Some(PackRecord {
            id,
            name,
            version,
            sha256: v["sha256"].as_str().unwrap_or_default().to_owned(),
            mods,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackMod {
    pub id: String,
    pub version: String,
    pub sha256: String,
    pub on: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub format: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub game: String,
    pub mods: Vec<PackMod>,
}

fn valid_pack_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

fn hex_sha256(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn parse_quoted(input: &str) -> Result<(String, &str), String> {
    if !input.starts_with('"') {
        return Err(format!("{MANIFEST}: giá trị phải là chuỗi trong ngoặc kép"));
    }
    let mut out = String::new();
    let mut chars = input.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        match c {
            '"' => return Ok((out, &input[i + 1..])),
            '\\' => {
                let (_, esc) = chars
                    .next()
                    .ok_or_else(|| format!("{MANIFEST}: chuỗi không đóng"))?;
                out.push(match esc {
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    '"' => '"',
                    '\\' => '\\',
                    other => return Err(format!("{MANIFEST}: escape không hỗ trợ: \\{other}")),
                });
            }
            c => out.push(c),
        }
    }
    Err(format!("{MANIFEST}: chuỗi không đóng"))
}

fn parse_string(value: &str) -> Result<String, String> {
    let (s, rest) = parse_quoted(value.trim())?;
    if !rest.trim().is_empty() {
        return Err(format!("{MANIFEST}: ký tự thừa sau chuỗi"));
    }
    Ok(s)
}

fn check_string_array(value: &str) -> Result<(), String> {
    let inner = value
        .trim()
        .strip_prefix('[')
        .and_then(|v| v.strip_suffix(']'))
        .ok_or_else(|| format!("{MANIFEST}: mảng chuỗi không hợp lệ"))?;
    let mut rest = inner.trim();
    while !rest.is_empty() {
        let (_, after) = parse_quoted(rest)?;
        rest = after.trim_start();
        if rest.is_empty() {
            break;
        }
        rest = rest
            .strip_prefix(',')
            .ok_or_else(|| format!("{MANIFEST}: mảng chuỗi không hợp lệ"))?
            .trim_start();
    }
    Ok(())
}

/// Reads the small TOML subset `.hpack` manifests use; unknown keys are refused.
pub fn parse_manifest(text: &str) -> Result<Manifest, String> {
    let mut format = None;
    let mut id = None;
    let mut name = None;
    let mut version = None;
    let mut game = None;
    let mut mods: Vec<PackMod> = Vec::new();
    let mut cur: Option<PackMod> = None;
    let mut lines = text.lines();
    while let Some(raw) = lines.next() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[mods]]" {
            if let Some(m) = cur.take() {
                mods.push(m);
            }
            cur = Some(PackMod {
                id: String::new(),
                version: String::new(),
                sha256: String::new(),
                on: true,
            });
            continue;
        }
        if line.starts_with('[') {
            return Err(format!("{MANIFEST}: bảng không hỗ trợ: {line}"));
        }
        let (key, value) = line
            .split_once('=')
            .ok_or_else(|| format!("{MANIFEST}: dòng không hợp lệ: {line}"))?;
        let (key, value) = (key.trim(), value.trim());
        if value.starts_with("\"\"\"") {
            // Multi-line description only; its text is not needed here.
            if key != "description" || cur.is_some() {
                return Err(format!("{MANIFEST}: khóa không hỗ trợ: {key}"));
            }
            if !value[3..].contains("\"\"\"")
                && !lines.by_ref().any(|rest| rest.contains("\"\"\""))
            {
                return Err(format!("{MANIFEST}: thiếu \"\"\" đóng cho {key}"));
            }
            continue;
        }
        let mut value = value.to_owned();
        while value.starts_with('[') && value.matches('[').count() > value.matches(']').count() {
            let next = lines
                .next()
                .ok_or_else(|| format!("{MANIFEST}: thiếu ] đóng cho {key}"))?;
            value.push(' ');
            value.push_str(next.trim());
        }
        if let Some(m) = cur.as_mut() {
            match key {
                "id" => m.id = parse_string(&value)?,
                "version" => m.version = parse_string(&value)?,
                "sha256" => m.sha256 = parse_string(&value)?,
                "on" => {
                    m.on = match value.as_str() {
                        "true" => true,
                        "false" => false,
                        _ => return Err(format!("{MANIFEST}: on phải là true hoặc false")),
                    }
                }
                _ => return Err(format!("{MANIFEST}: khóa lạ trong [[mods]]: {key}")),
            }
        } else {
            match key {
                "format" => {
                    format = Some(
                        value
                            .parse::<u32>()
                            .map_err(|_| format!("{MANIFEST}: format phải là số"))?,
                    )
                }
                "id" => id = Some(parse_string(&value)?),
                "name" => name = Some(parse_string(&value)?),
                "version" => version = Some(parse_string(&value)?),
                "game" => game = Some(parse_string(&value)?),
                "description" => {
                    parse_string(&value)?;
                }
                "authors" => check_string_array(&value)?,
                _ => return Err(format!("{MANIFEST}: khóa lạ: {key}")),
            }
        }
        let _ = &mut lines;
    }
    if let Some(m) = cur.take() {
        mods.push(m);
    }
    let format = format.ok_or_else(|| format!("{MANIFEST}: thiếu format"))?;
    if format != 1 {
        return Err(format!("{MANIFEST}: định dạng {format} không được hỗ trợ"));
    }
    let id = id.ok_or_else(|| format!("{MANIFEST}: thiếu id"))?;
    if !valid_pack_id(&id) {
        return Err(format!("{MANIFEST}: id {id:?} không hợp lệ"));
    }
    let name = name.ok_or_else(|| format!("{MANIFEST}: thiếu name"))?;
    let version = version.ok_or_else(|| format!("{MANIFEST}: thiếu version"))?;
    let game = game.ok_or_else(|| format!("{MANIFEST}: thiếu game"))?;
    if name.trim().is_empty() || version.trim().is_empty() || game.trim().is_empty() {
        return Err(format!("{MANIFEST}: name, version và game không được rỗng"));
    }
    for (i, m) in mods.iter().enumerate() {
        if !valid_pack_id(&m.id) || !hex_sha256(&m.sha256) || m.version.is_empty() {
            return Err(format!(
                "{MANIFEST}: mod {:?} cần id, version và sha256 lowercase 64 ký tự",
                m.id
            ));
        }
        if mods[..i].iter().any(|o| o.id == m.id) {
            return Err(format!("{MANIFEST}: mod {} bị lặp", m.id));
        }
    }
    Ok(Manifest {
        format,
        id,
        name,
        version,
        game,
        mods,
    })
}

/// An override path under `overrides/`: a settings file, a resource pack zip, or a listed mod's saved settings.
fn check_override(path: &str, manifest: &Manifest) -> Result<(), String> {
    let parts: Vec<&str> = path.split('/').collect();
    let plain = |p: &&str| {
        !p.is_empty()
            && !p.starts_with('.')
            && p.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-+ ".contains(&b))
    };
    let ok = match parts.as_slice() {
        [file] => SETTINGS.contains(file),
        ["resourcepacks", name] => plain(name) && name.ends_with(".zip"),
        ["horizon-mods", dir, id, rest @ ..] => {
            *dir == STORAGE
                && manifest.mods.iter().any(|m| m.id == *id)
                && !rest.is_empty()
                && rest.iter().all(plain)
        }
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "overrides/{path}: chỉ cho phép {}, resourcepacks/<tên>.zip và horizon-mods/{STORAGE}/<mod đã khai báo>/",
            SETTINGS.join(", ")
        )
        .into())
    }
}

struct Bundle {
    manifest: Manifest,
    overrides: Vec<String>,
}

fn read_bundle(data: &[u8]) -> R<Bundle> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    let mut text = String::new();
    {
        let entry = archive
            .by_name(MANIFEST)
            .map_err(|_| format!("{MANIFEST}: thiếu trong file modpack"))?;
        entry.take((1 << 20) + 1).read_to_string(&mut text)?;
    }
    if text.len() > (1 << 20) {
        return Err(format!("{MANIFEST}: quá lớn").into());
    }
    let manifest = parse_manifest(&text)?;
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    let mut overrides = Vec::new();
    let mut total: u64 = 0;
    for name in names {
        if name == MANIFEST {
            continue;
        }
        let entry = archive.by_name(&name)?;
        if entry.is_dir() {
            continue;
        }
        let Some(rest) = name.strip_prefix(OVERRIDES) else {
            return Err(format!("{name}: modpack chỉ chứa {MANIFEST} và overrides/").into());
        };
        check_override(rest, &manifest)?;
        if entry.size() > MAX_OVERRIDE {
            return Err(format!("{name}: file quá lớn").into());
        }
        total += entry.size();
        overrides.push(rest.to_owned());
    }
    if total > MAX_OVERRIDES {
        return Err("overrides của modpack quá lớn".into());
    }
    overrides.sort();
    Ok(Bundle {
        manifest,
        overrides,
    })
}

fn extract_overrides(
    data: &[u8],
    overrides: &[String],
    manifest: &Manifest,
    home: &Path,
) -> R<()> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))?;
    let mut written: Vec<PathBuf> = Vec::new();
    let mut total: u64 = 0;
    for name in overrides {
        let target = home.join(name);
        let result = (|| -> R<()> {
            check_override(name, manifest)?;
            let entry = archive.by_name(&format!("{OVERRIDES}{name}"))?;
            if let Some(dir) = target.parent() {
                fs::create_dir_all(dir)?;
            }
            let mut out = fs::File::create(&target)?;
            let copied = std::io::copy(&mut entry.take(MAX_OVERRIDE + 1), &mut out)?;
            total += copied;
            if copied > MAX_OVERRIDE || total > MAX_OVERRIDES {
                return Err(format!("{name}: overrides vượt quá giới hạn dung lượng").into());
            }
            Ok(())
        })();
        match result {
            Ok(()) => written.push(target),
            Err(e) => {
                let _ = fs::remove_file(&target);
                for done in &written {
                    let _ = fs::remove_file(done);
                }
                return Err(e);
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn install_into(
    dir: &Path,
    data: &[u8],
    bundle: &Bundle,
    version: &Value,
    projects: &[Value],
    file_name: &str,
    say: &dyn Fn(String),
    fetch: &dyn Fn(&str) -> R<Vec<u8>>,
) -> R<String> {
    let manifest = &bundle.manifest;
    let work = dir.join(&manifest.id);
    let home = work.join("home");
    fs::create_dir_all(home.join("horizon-mods"))?;
    let total = manifest.mods.len();
    let mut installed = Vec::new();
    for (i, m) in manifest.mods.iter().enumerate() {
        say(format!("Đang tải mod {}/{}: {}", i + 1, total, m.id));
        let mp = projects
            .iter()
            .find(|p| p["id"].as_str() == Some(m.id.as_str()) && p["kind"] == "mod")
            .ok_or_else(|| format!("Modpack cần mod {}, không có trong danh mục", m.id))?;
        let mv = mp["versions"]
            .as_array()
            .and_then(|a| {
                a.iter().find(|v| {
                    v["version"].as_str() == Some(m.version.as_str())
                        && v["file"]["sha256"].as_str() == Some(m.sha256.as_str())
                })
            })
            .ok_or_else(|| format!("Modpack cần {} {}, không có trong danh mục", m.id, m.version))?;
        let url = mv["file"]["url"].as_str().ok_or("Mod thiếu liên kết tải")?;
        let bytes = fetch(url)?;
        if core::sha256_hex(&bytes) != m.sha256 {
            return Err(format!("Mod {} sai SHA-256", m.id).into());
        }
        let mods = home.join("horizon-mods");
        let target = mods.join(format!("{}.hmod", m.id));
        let tmp = mods.join(format!(".{}.part", m.id));
        fs::write(&tmp, &bytes)?;
        fs::rename(&tmp, &target)?;
        core::set_mod_enabled_in_home(&home, &m.id, m.on)?;
        installed.push(format!("{} {}", m.id, m.version));
    }
    if !work.join(RECORD).exists() {
        say("Đang chép cấu hình của modpack...".into());
        extract_overrides(data, &bundle.overrides, manifest, &home)?;
    }
    let tmp = work.join(format!(".{file_name}.part"));
    fs::write(&tmp, data)?;
    fs::rename(&tmp, work.join(file_name))?;
    let record = PackRecord {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: version["version"]
            .as_str()
            .unwrap_or(manifest.version.as_str())
            .to_owned(),
        sha256: version["file"]["sha256"].as_str().unwrap_or_default().to_owned(),
        mods: installed,
    };
    fs::write(work.join(RECORD), serde_json::to_vec_pretty(&record.to_json())?)?;
    Ok(format!("{} {}", record.name, record.version))
}

fn install_with(
    project: &Value,
    projects: &[Value],
    say: &dyn Fn(String),
    fetch: &dyn Fn(&str) -> R<Vec<u8>>,
    dir: &Path,
) -> R<String> {
    let id = project["id"].as_str().ok_or("Modpack thiếu mã")?;
    if !valid_pack_id(id) {
        return Err("Mã modpack không hợp lệ".into());
    }
    let version = core::latest_version(project)?;
    let file = &version["file"];
    let url = file["url"].as_str().ok_or("Modpack thiếu liên kết tải")?;
    let sha = file["sha256"].as_str().ok_or("Modpack thiếu SHA-256")?;
    let file_name = file["name"].as_str().unwrap_or_default();
    let plain = |s: &str| !s.is_empty() && !s.starts_with('.') && !s.contains(['/', '\\', ':']);
    if !plain(file_name) {
        return Err("Tên file modpack không an toàn".into());
    }
    say(format!(
        "Đang tải modpack {}...",
        project["name"].as_str().unwrap_or(id)
    ));
    let data = fetch(url)?;
    if core::sha256_hex(&data) != sha {
        return Err("File modpack sai SHA-256".into());
    }
    let bundle = read_bundle(&data)?;
    if bundle.manifest.id != id {
        return Err("Mã modpack trong file không khớp danh mục".into());
    }
    let fresh = !dir.join(id).join(RECORD).exists();
    let result = install_into(dir, &data, &bundle, version, projects, file_name, say, fetch);
    if result.is_err() && fresh {
        let _ = fs::remove_dir_all(dir.join(id));
    }
    result
}

/// Installs or updates registry modpack `project`; the profile's saves and options are kept.
pub fn install(project: &Value, projects: &[Value], say: &dyn Fn(String)) -> R<String> {
    install_with(project, projects, say, &core::fetch, &packs_dir())
}

fn installed_in(dir: &Path) -> Vec<PackRecord> {
    let mut packs: Vec<PackRecord> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let text = fs::read_to_string(e.path().join(RECORD)).ok()?;
            let v: Value = serde_json::from_str(&text).ok()?;
            let record = PackRecord::from_json(&v)?;
            (e.path().file_name()?.to_str()? == record.id).then_some(record)
        })
        .collect();
    packs.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    packs
}

pub fn installed() -> Vec<PackRecord> {
    installed_in(&packs_dir())
}

/// The profile's game folder and home folder of an installed modpack.
pub fn profile(pack_id: &str) -> R<(PathBuf, PathBuf)> {
    if !valid_pack_id(pack_id) {
        return Err("Mã modpack không hợp lệ".into());
    }
    let known = installed_in(&packs_dir()).iter().any(|p| p.id == pack_id);
    if !known {
        return Err(format!("Chưa cài modpack {pack_id}").into());
    }
    let home = packs_dir().join(pack_id).join("home");
    fs::create_dir_all(&home)?;
    Ok((home.clone(), home))
}

pub fn remove(id: &str) -> R<()> {
    remove_in(&packs_dir(), id)
}

fn remove_in(packs_dir: &Path, id: &str) -> R<()> {
    if !valid_pack_id(id) {
        return Err("Mã modpack không hợp lệ".into());
    }
    let dir = packs_dir.join(id);
    if !dir.join(RECORD).is_file() {
        return Err(format!("Không có modpack {id}").into());
    }
    fs::remove_dir_all(dir)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn manifests_parse_and_bad_ones_are_refused() {
        let text = r#"
# comment
format = 1
id = "cozy"
name = "Cozy"
version = "1.0.0"
description = """
multi line
"""
authors = ["A", "B"]
game = "26.4.1"

[[mods]]
id = "coords_hud"
version = "0.1.0"
sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
on = false

[[mods]]
id = "shader_one"
version = "2.0"
sha256 = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
"#;
        let m = parse_manifest(text).unwrap();
        assert_eq!(m.format, 1);
        assert_eq!((m.id.as_str(), m.name.as_str(), m.version.as_str()), ("cozy", "Cozy", "1.0.0"));
        assert_eq!(m.mods.len(), 2);
        assert!(!m.mods[0].on);
        assert!(m.mods[1].on);

        for bad in [
            &text.replace("format = 1", "format = 2")[..],
            &text.replace("id = \"cozy\"", "id = \"Cozy!\"")[..],
            &text.replace("on = false", "on = maybe")[..],
            &text.replace("game = \"26.4.1\"", "game = \"26.4.1\"\nextra = \"x\"")[..],
            &text.replace(SHA_A, "aaa")[..],
        ] {
            assert!(parse_manifest(bad).is_err(), "{bad}");
        }
        let dup = format!(
            "format = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\ngame = \"g\"\n[[mods]]\nid = \"m\"\nversion = \"1\"\nsha256 = \"{SHA_A}\"\n[[mods]]\nid = \"m\"\nversion = \"2\"\nsha256 = \"{SHA_A}\"\n"
        );
        assert!(parse_manifest(&dup).is_err());
    }

    #[test]
    fn override_paths_are_restricted() {
        let m = parse_manifest(&format!(
            "format = 1\nid = \"a\"\nname = \"A\"\nversion = \"1\"\ngame = \"g\"\n[[mods]]\nid = \"coords_hud\"\nversion = \"1\"\nsha256 = \"{SHA_A}\"\n"
        ))
        .unwrap();
        for ok in [
            "options.txt",
            "resourcepacks/Cozy Look.zip",
            "horizon-mods/.horizon-mod-data/coords_hud/corner.txt",
        ] {
            assert!(check_override(ok, &m).is_ok(), "{ok}");
        }
        for bad in [
            "../options.txt",
            "servers.dat",
            "resourcepacks/x.txt",
            "resourcepacks/.hidden.zip",
            "horizon-mods/.horizon-mod-data/other_mod/x",
            "horizon-mods/coords_hud.hmod",
        ] {
            assert!(check_override(bad, &m).is_err(), "{bad}");
        }
    }

    fn registry(dir: &Path, pack_name: &str, options: &str, mod_bytes: &[u8]) -> Vec<Value> {
        let hmod = dir.join("coords_hud.hmod");
        fs::write(&hmod, mod_bytes).unwrap();
        let mod_sha = core::sha256_hex(mod_bytes);
        let hpack = dir.join(pack_name);
        let mut zip = zip::ZipWriter::new(fs::File::create(&hpack).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        zip.start_file(MANIFEST, o).unwrap();
        write!(
            zip,
            "format = 1\nid = \"cozy\"\nname = \"Cozy\"\nversion = \"1.0.0\"\ngame = \"26.4.1\"\n[[mods]]\nid = \"coords_hud\"\nversion = \"0.1.0\"\nsha256 = \"{mod_sha}\"\non = false\n"
        )
        .unwrap();
        zip.start_file("overrides/options.txt", o).unwrap();
        zip.write_all(options.as_bytes()).unwrap();
        zip.start_file("overrides/resourcepacks/Look.zip", o).unwrap();
        zip.write_all(b"zip").unwrap();
        zip.finish().unwrap();
        let pack_sha = core::sha256_hex(&fs::read(&hpack).unwrap());
        vec![
            json!({"id": "coords_hud", "kind": "mod", "name": "Coords", "versions": [{
                "version": "0.1.0", "published": "2026-12-28",
                "file": {"name": "coords_hud.hmod", "url": "test://hmod", "sha256": mod_sha}
            }]}),
            json!({"id": "cozy", "kind": "modpack", "name": "Cozy", "versions": [{
                "version": pack_name.trim_start_matches("cozy-").trim_end_matches(".hpack"),
                "published": "2026-12-28",
                "file": {"name": pack_name, "url": "test://pack", "sha256": pack_sha}
            }]}),
        ]
    }

    #[test]
    fn a_pack_installs_as_a_profile_with_mods_and_overrides() {
        let dir = std::env::temp_dir().join(format!("horizon-next-pack-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let packs = dir.join("packs");
        let projects = registry(&dir, "cozy-1.0.0.hpack", "renderDistance:8\n", b"mod-v1");
        let fetch = |url: &str| -> R<Vec<u8>> {
            match url {
                "test://hmod" => Ok(fs::read(dir.join("coords_hud.hmod"))?),
                "test://pack" => Ok(fs::read(dir.join("cozy-1.0.0.hpack"))?),
                _ => Err("unexpected url".into()),
            }
        };
        let msg = install_with(&projects[1], &projects, &|_| {}, &fetch, &packs).unwrap();
        assert_eq!(msg, "Cozy 1.0.0");
        let home = packs.join("cozy").join("home");
        assert_eq!(fs::read(home.join("horizon-mods/coords_hud.hmod")).unwrap(), b"mod-v1");
        let list = fs::read_to_string(home.join("horizon-mods.txt")).unwrap();
        assert!(!list.contains("mod.coords_hud"), "the pack turns it off");
        assert_eq!(fs::read_to_string(home.join("options.txt")).unwrap(), "renderDistance:8\n");
        assert!(home.join("resourcepacks/Look.zip").is_file());
        let records = installed_in(&packs);
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].id, "cozy");
        assert_eq!(records[0].mods, ["coords_hud 0.1.0"]);

        // Updating keeps the player's own settings but replaces the mods.
        fs::write(home.join("options.txt"), "renderDistance:12\n").unwrap();
        fs::write(home.join("saves.txt"), "my world").unwrap();
        let newer = registry(&dir, "cozy-1.1.0.hpack", "renderDistance:4\n", b"mod-v2");
        let fetch2 = |url: &str| -> R<Vec<u8>> {
            match url {
                "test://hmod" => Ok(fs::read(dir.join("coords_hud.hmod"))?),
                "test://pack" => Ok(fs::read(dir.join("cozy-1.1.0.hpack"))?),
                _ => Err("unexpected url".into()),
            }
        };
        install_with(&newer[1], &newer, &|_| {}, &fetch2, &packs).unwrap();
        assert_eq!(fs::read(home.join("horizon-mods/coords_hud.hmod")).unwrap(), b"mod-v2");
        assert_eq!(fs::read_to_string(home.join("options.txt")).unwrap(), "renderDistance:12\n");
        assert_eq!(fs::read_to_string(home.join("saves.txt")).unwrap(), "my world");
        assert_eq!(installed_in(&packs)[0].version, "1.1.0");
        remove_in(&packs, "cozy").unwrap();
        assert!(installed_in(&packs).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
