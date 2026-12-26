//! This fork's launcher updates: its own GitHub releases, trusted only when signed by its own keys.
//! Upstream's signed releases list and keys play no part.

use crate::backend::{self, Pinned, Release, Staged};
use horizon_release_sign::{PublicKey, SIGNATURE, SUMS};
use std::io::Read;
use std::path::Path;

const REPOSITORY: &str = "GhastlyVN/horizon";
const BASE: &str = "https://github.com/GhastlyVN/horizon/releases/download/{tag}/{file}";
const LIST: &str = "https://api.github.com/repos/GhastlyVN/horizon/releases?per_page=100";
const MAX_LIST: u64 = 8 << 20;

fn keys() -> Vec<PublicKey> {
    horizon_release_sign::trusted_keys_for(REPOSITORY)
}

/// The fork's launcher releases with `asset`, newest first. Nothing here is trusted: a release is
/// installed only after [`verified`].
pub(crate) fn releases(asset: Option<&str>) -> Result<Vec<Release>, String> {
    let response = crate::dist::open(LIST)?.ok_or("The release list was not found.")?;
    let mut body = Vec::new();
    response
        .into_reader()
        .take(MAX_LIST)
        .read_to_end(&mut body)
        .map_err(|e| e.to_string())?;
    parse(&body, asset)
}

fn parse(body: &[u8], asset: Option<&str>) -> Result<Vec<Release>, String> {
    let list: Vec<serde_json::Value> = serde_json::from_slice(body).map_err(|e| e.to_string())?;
    let flag = |r: &serde_json::Value, name: &str| r[name].as_bool().unwrap_or(false);
    let mut out: Vec<Release> = list
        .iter()
        .filter(|r| !flag(r, "draft") && !flag(r, "prerelease"))
        .filter_map(|r| {
            let tag = r["tag_name"].as_str()?;
            backend::launcher_version(tag)?;
            let found = r["assets"]
                .as_array()?
                .iter()
                .find(|a| a["name"].as_str() == asset)?;
            let url = horizon_release_sign::dist::fill(BASE, tag, asset?);
            Some(Release {
                tag: tag.to_owned(),
                name: r["name"].as_str().unwrap_or(tag).to_owned(),
                body: String::new(),
                date: String::new(),
                time: String::new(),
                asset: Some((url, found["size"].as_u64()?)),
                withdrawn: false,
                prerelease: false,
                nightly: None,
                minecraft: None,
            })
        })
        .collect();
    out.sort_by(|a, b| backend::compare_launcher_versions(&b.tag, &a.tag));
    Ok(out)
}

/// The signed SHA-256 of `asset`, only for a launcher release strictly newer than `own` whose
/// `SHA256SUMS` one of `keys` signed for that very tag.
fn verified(
    tag: &str,
    own: &str,
    asset: &str,
    sums: &[u8],
    signature: &[u8],
    keys: &[PublicKey],
) -> Result<String, String> {
    if backend::launcher_version(tag).is_none()
        || backend::compare_launcher_versions(tag, own).is_le()
    {
        return Err(format!("{tag} is not a newer launcher release."));
    }
    let signature = String::from_utf8_lossy(signature);
    horizon_release_sign::signed_digest(tag, asset, Some(sums), Some(&signature), keys)
}

/// What to download for `tag`, with the `SHA256SUMS` and signature that prove it.
pub(crate) fn pinned(tag: &str, own: &str, asset: &str) -> Result<(Pinned, [Vec<u8>; 2]), String> {
    let bases = vec![BASE.to_owned()];
    let (sha256, proof) = crate::dist::small_set_from(
        &bases,
        tag,
        &[SUMS, SIGNATURE],
        crate::dist::MAX_SUMS,
        |files| {
            let [sums, signature] = [&files[0], &files[1]].map(|f| f.clone().unwrap_or_default());
            let sha256 = verified(tag, own, asset, &sums, &signature, &keys())?;
            Ok((sha256, [sums, signature]))
        },
    )?
    .ok_or_else(|| format!("{tag} has no {SUMS}."))?;
    let pinned = Pinned {
        bases,
        tag: tag.to_owned(),
        name: asset.to_owned(),
        sha256,
        size: None,
    };
    Ok((pinned, proof))
}

/// A downloaded update proven again from the files kept beside it, before it is installed. The
/// SHA-256 comes from the signed list, never from whoever started the install.
pub(crate) fn offered_stage(
    work: &Path,
    staged: &Staged,
    own: &str,
    asset: &str,
) -> Result<Staged, String> {
    offered_stage_with(work, staged, own, asset, &keys())
}

fn offered_stage_with(
    work: &Path,
    staged: &Staged,
    own: &str,
    asset: &str,
    keys: &[PublicKey],
) -> Result<Staged, String> {
    let stage = backend::stage_folder(work, &staged.payload)
        .ok_or("This is not a launcher update this launcher downloaded.")?;
    let read = |name| std::fs::read(stage.join(name)).map_err(|e| e.to_string());
    let sha256 = verified(
        &staged.tag,
        own,
        asset,
        &read(SUMS)?,
        &read(SIGNATURE)?,
        keys,
    )?;
    Ok(Staged {
        sha256,
        ..staged.clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_release_sign::SigningKey;

    const ASSET: &str = "horizon-launcher-windows-x64.zip";

    #[test]
    fn only_a_newer_release_signed_by_our_key_for_that_tag_is_accepted() {
        let ours = SigningKey::generate().unwrap().0;
        let theirs = SigningKey::generate().unwrap().0;
        let keys = [ours.public()];
        let sha = "a".repeat(64);
        let sums = format!("{sha}  {ASSET}\n");
        let sig = ours.sign("launcher@0.3.0", sums.as_bytes());
        let check = |tag, own, sums: &str, sig: &str| {
            verified(tag, own, ASSET, sums.as_bytes(), sig.as_bytes(), &keys)
        };
        let (new, old) = ("launcher@0.3.0", "launcher@0.2.7");
        assert_eq!(check(new, old, &sums, &sig), Ok(sha));
        // Same version, or older: never installed.
        assert!(check(new, new, &sums, &sig).is_err());
        assert!(check(new, "launcher@0.4.0", &sums, &sig).is_err());
        // A signature for another tag, altered sums, another key, no signature.
        assert!(check("launcher@0.9.0", old, &sums, &sig).is_err());
        assert!(check(new, old, &sums.replace('a', "b"), &sig).is_err());
        let wrong = theirs.sign(new, sums.as_bytes());
        assert!(check(new, old, &sums, &wrong).is_err());
        assert!(check(new, old, &sums, "").is_err());
    }

    #[test]
    fn a_stage_is_proven_from_its_signed_files() {
        let ours = SigningKey::generate().unwrap().0;
        let keys = [ours.public()];
        let work = tempfile::tempdir().unwrap();
        let stage = backend::new_stage_folder(work.path()).unwrap();
        let sha = "c".repeat(64);
        let sums = format!("{sha}  {ASSET}\n");
        std::fs::write(stage.join(SUMS), &sums).unwrap();
        std::fs::write(
            stage.join(SIGNATURE),
            ours.sign("launcher@0.3.0", sums.as_bytes()),
        )
        .unwrap();
        let mut staged = Staged {
            tag: "launcher@0.3.0".into(),
            payload: stage.join("payload"),
            sha256: "0".repeat(64),
        };
        let check = |staged: &Staged| {
            offered_stage_with(work.path(), staged, "launcher@0.2.7", ASSET, &keys)
        };
        // The digest comes from the signed list, not from the caller.
        assert_eq!(check(&staged).unwrap().sha256, sha);
        std::fs::write(stage.join(SUMS), sums.replace('c', "d")).unwrap();
        assert!(check(&staged).is_err());
        staged.payload = work.path().join("elsewhere").join("payload");
        assert!(check(&staged).is_err());
    }

    #[test]
    fn the_list_offers_only_published_launcher_releases_with_the_asset() {
        let release = |tag: &str, draft: bool, asset: &str| {
            serde_json::json!({"tag_name": tag, "draft": draft, "prerelease": false,
                "assets": [{"name": asset, "size": 1, "browser_download_url": "https://evil.example/x"}]})
        };
        let list = serde_json::json!([
            release("launcher@0.2.7", false, ASSET),
            release("launcher@0.10.0", false, ASSET),
            release("launcher@0.11.0", true, ASSET),
            release("launcher@0.12.0", false, "other.zip"),
            release("elyby-nightly", false, ASSET),
        ]);
        let found = parse(list.to_string().as_bytes(), Some(ASSET)).unwrap();
        let tags: Vec<_> = found.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["launcher@0.10.0", "launcher@0.2.7"]);
        let url = &found[0].asset.as_ref().unwrap().0;
        assert!(url.starts_with("https://github.com/GhastlyVN/horizon/releases/download/"));
    }
}
