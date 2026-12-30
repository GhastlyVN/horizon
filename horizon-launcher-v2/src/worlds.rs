//! Saved worlds of an instance and ZIP backups for them.

use crate::models::WorldInfo;
use crate::store;
use crate::util;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

pub fn saves_dir(base: &Path, instance_id: &str) -> PathBuf {
    store::instance_dir(base, instance_id).join("saves")
}

fn modified_unix(path: &Path) -> u64 {
    fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn list_worlds(base: &Path, instance_id: &str) -> Vec<WorldInfo> {
    let mut worlds = Vec::new();
    let Ok(entries) = fs::read_dir(saves_dir(base, instance_id)) else {
        return worlds;
    };
    for entry in entries.flatten() {
        let dir = entry.path();
        if !dir.is_dir() || !dir.join("level.dat").is_file() {
            continue;
        }
        let Some(folder) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        worlds.push(WorldInfo {
            name: folder.clone(),
            folder,
            version: None,
            modified: modified_unix(&dir.join("level.dat")),
            size_bytes: store::dir_size(&dir),
        });
    }
    worlds.sort_by(|a, b| {
        b.modified
            .cmp(&a.modified)
            .then_with(|| a.name.cmp(&b.name))
    });
    worlds
}

/// A world folder name safe to hand to `--quickPlaySingleplayer`.
pub fn playable_folder(folder: &str) -> bool {
    let trimmed = folder.trim();
    !trimmed.is_empty()
        && trimmed == folder
        && trimmed != "."
        && trimmed != ".."
        && !folder.contains(['/', '\\', ':', '\0'])
        && !folder.starts_with('.')
}

fn add_dir_to_zip(
    zip: &mut ZipWriter<File>,
    root: &Path,
    dir: &Path,
    options: SimpleFileOptions,
) -> Result<(), String> {
    let entries =
        fs::read_dir(dir).map_err(|e| format!("Không đọc được {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if meta.file_type().is_symlink() {
            continue;
        }
        let Some(rel) = path.strip_prefix(root).ok() else {
            continue;
        };
        let rel_name = rel.to_string_lossy().replace('\\', "/");
        if meta.is_dir() {
            zip.add_directory(format!("{rel_name}/"), options)
                .map_err(|e| format!("Không ghi được thư mục vào ZIP: {e}"))?;
            add_dir_to_zip(zip, root, &path, options)?;
        } else if meta.is_file() {
            zip.start_file(rel_name, options)
                .map_err(|e| format!("Không ghi được tệp vào ZIP: {e}"))?;
            let mut file =
                File::open(&path).map_err(|e| format!("Không mở được {}: {e}", path.display()))?;
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let read = file
                    .read(&mut buf)
                    .map_err(|e| format!("Không đọc được {}: {e}", path.display()))?;
                if read == 0 {
                    break;
                }
                zip.write_all(&buf[..read])
                    .map_err(|e| format!("Không ghi được ZIP: {e}"))?;
            }
        }
    }
    Ok(())
}

/// Packs `saves/<folder>` into a ZIP under the launcher's backups folder and returns its path.
pub fn backup_world(base: &Path, instance_id: &str, folder: &str) -> Result<PathBuf, String> {
    if !playable_folder(folder) {
        return Err("Tên thư mục thế giới không hợp lệ.".into());
    }
    let world = saves_dir(base, instance_id).join(folder);
    if !world.join("level.dat").is_file() {
        return Err("Không tìm thấy thế giới này trong instance.".into());
    }
    let backups = store::backups_dir(base);
    fs::create_dir_all(&backups).map_err(|e| format!("Không tạo được thư mục sao lưu: {e}"))?;
    let slug = {
        let s = util::slugify(folder, 24);
        if s.is_empty() { "world".to_string() } else { s }
    };
    let path = backups.join(format!(
        "{instance_id}-{slug}-{}.zip",
        crate::models::now_unix()
    ));
    let file = File::create(&path).map_err(|e| format!("Không tạo được tệp sao lưu: {e}"))?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let result = add_dir_to_zip(&mut zip, &world, &world, options);
    let finish = zip.finish();
    if let Err(error) = result {
        drop(finish);
        let _ = fs::remove_file(&path);
        return Err(error);
    }
    finish.map_err(|e| format!("Không hoàn tất được tệp ZIP: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_base(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "hlv2-worlds-{tag}-{}-{}",
            std::process::id(),
            crate::models::now_unix()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn lists_only_world_folders_with_level_dat() {
        let base = temp_base("list");
        let saves = base.join("instances").join("default").join("saves");
        fs::create_dir_all(saves.join("My World").join("region")).unwrap();
        fs::write(saves.join("My World").join("level.dat"), b"nbt").unwrap();
        fs::write(
            saves.join("My World").join("region").join("r.0.0.mca"),
            b"region",
        )
        .unwrap();
        fs::create_dir_all(saves.join("not-a-world")).unwrap();
        let worlds = list_worlds(&base, "default");
        assert_eq!(worlds.len(), 1);
        assert_eq!(worlds[0].folder, "My World");
        assert!(worlds[0].size_bytes >= 7);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn backup_writes_a_valid_zip() {
        let base = temp_base("backup");
        let world = base
            .join("instances")
            .join("default")
            .join("saves")
            .join("My World");
        fs::create_dir_all(world.join("region")).unwrap();
        fs::write(world.join("level.dat"), b"nbt-data").unwrap();
        fs::write(world.join("region").join("r.0.0.mca"), b"region-data").unwrap();
        let zip_path = backup_world(&base, "default", "My World").unwrap();
        assert!(zip_path.is_file());
        let mut archive = zip::ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let mut names: Vec<String> = (0..archive.len())
            .map(|i| archive.by_index(i).unwrap().name().to_owned())
            .collect();
        names.sort();
        assert!(names.contains(&"level.dat".to_string()));
        assert!(names.contains(&"region/r.0.0.mca".to_string()));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn world_folders_are_validated() {
        assert!(playable_folder("My World"));
        assert!(!playable_folder("../x"));
        assert!(!playable_folder("a/b"));
        assert!(!playable_folder(""));
        assert!(!playable_folder(".hidden"));
    }
}
