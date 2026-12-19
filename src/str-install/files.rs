//! Prepare a complete list of files before touching the game. The Nexus
//! distribution is a Data tree with the client in a sibling directory.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use super::Reporter;
use crate::archive;
use crate::config::InstallManifest;
use crate::paths::safe_rel_path;
use crate::plugins::existing_child;

pub(super) fn find_str_root(stage: &Path) -> Option<PathBuf> {
    let root = archive::resolve_mod_root(stage);
    [
        root.clone(),
        root.join("SkyrimTogetherReborn"),
        root.join("Data/SkyrimTogetherReborn"),
    ]
    .into_iter()
    .find(|candidate| candidate.join("SkyrimTogether.exe").is_file())
}

/// Normalize the Nexus ZIP inside staging only. A repack may already have a
/// Data directory next to the executable, and needs no conversion.
pub(super) fn prepare_data(client: &Path) -> Result<(), String> {
    if client
        .file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("SkyrimTogetherReborn"))
    {
        let parent = client.parent().ok_or("Missing archive root")?;
        let data = client.join("Data");
        fs::create_dir_all(&data).map_err(|e| e.to_string())?;
        for name in [
            "SkyrimTogether.esp",
            "SkyrimTogetherQuestPatches.esp",
            "meshes",
            "scripts",
            "SkyrimTogetherRebornBehaviors",
        ] {
            let src = existing_child(parent, name);
            if src.exists() {
                let dest = data.join(name);
                if dest.exists() {
                    return Err(format!(
                        "ZIP contains two copies of {name}. Use the original Nexus ZIP."
                    ));
                }
                fs::rename(&src, &dest).map_err(|e| format!("Stage {name}: {e}"))?;
            }
        }
    }
    let plugins = crate::plugins::find_str_plugins(&client.join("Data"));
    if plugins.len() != crate::plugins::STR_PLUGINS.len() {
        return Err("Incomplete Skyrim Together ZIP. Both SkyrimTogether.esp and SkyrimTogetherQuestPatches.esp are required. Select the complete client archive from Nexus.".into());
    }
    Ok(())
}

pub(super) fn find_al_root(stage: &Path) -> Option<PathBuf> {
    let root = archive::resolve_mod_root(stage);
    [root.clone(), root.join("Data")]
        .into_iter()
        .find(|p| existing_child(p, "SKSE").is_dir())
}

const ORIGINALS: &str = ".str-launcher-originals";

/// Avoid following directory links into a different game or mod manager's
/// staging area. Reuse existing spelling instead of creating Scripts/scripts.
fn collect(
    src: &Path,
    dest: &Path,
    game: &Path,
    files: &mut BTreeMap<String, PathBuf>,
) -> Result<(), String> {
    if dest != game && dest.is_symlink() {
        return Err(format!(
            "Cannot merge into linked directory {}. Remove the previous deployment first.",
            dest.display()
        ));
    }
    for entry in fs::read_dir(src).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let target = existing_child(dest, &entry.file_name().to_string_lossy());
        let rel = target
            .strip_prefix(game)
            .map_err(|e| e.to_string())?
            .to_str()
            .ok_or("Invalid archive path")?
            .replace('\\', "/");
        if protected(&rel) || safe_rel_path(&rel).is_none() {
            return Err(format!(
                "Refusing to replace protected game file {rel}. Check the selected archive."
            ));
        }
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            collect(&entry.path(), &target, game, files)?;
        } else if files.insert(rel.clone(), entry.path()).is_some() {
            return Err(format!("Conflicting archive entries for {rel}"));
        }
    }
    Ok(())
}

fn protected(rel: &str) -> bool {
    let lower = rel.to_ascii_lowercase();
    lower.starts_with(".str-launcher")
        || matches!(
            lower.as_str(),
            "skyrimse.exe"
                | "skyrimselauncher.exe"
                | "_skyrimselauncher.exe"
                | "data/_resourcepack.bsa"
        )
        || lower.strip_prefix("data/").is_some_and(|name| {
            crate::plugins::BASE_PLUGINS
                .iter()
                .any(|p| p.eq_ignore_ascii_case(name))
        })
}

/// Move managed files aside on the same volume until the manifest is saved.
/// Keep displaced user files across reinstalls so Uninstall can restore them.
pub(super) fn deploy(
    game: &Path,
    client: &Path,
    library: &Path,
    old: &InstallManifest,
    manifest: &mut InstallManifest,
) -> Result<(), String> {
    let mut files = BTreeMap::new();
    collect(client, game, game, &mut files)?;
    let skse = existing_child(library, "SKSE");
    let dest = existing_child(&game.join("Data"), "SKSE");
    collect(&skse, &dest, game, &mut files)?;
    // The client ZIP also contains server defaults. Preserve the user's copy.
    files.retain(|key, _| {
        !key.eq_ignore_ascii_case("config/STServer.ini") || !game.join(key).exists()
    });
    let managed: BTreeSet<_> = old
        .files
        .iter()
        .filter(|rel| {
            !protected(rel)
                && safe_rel_path(rel).is_some()
                && !rel.eq_ignore_ascii_case("config/STServer.ini")
        })
        .cloned()
        .collect();
    if game.join(ORIGINALS).is_symlink() {
        return Err("The backup directory is a symbolic link. Move it aside and retry.".into());
    }
    let work = tempfile::Builder::new()
        .prefix(".str-launcher-update")
        .tempdir_in(game)
        .map_err(|e| format!("Cannot write to {}: {e}", game.display()))?;
    let mut moved = Vec::new();
    let mut added = Vec::new();
    let result = (|| -> Result<(), String> {
        for rel in managed
            .iter()
            .chain(files.keys().filter(|r| !managed.contains(*r)))
        {
            let target = game.join(rel);
            if target.is_file() || target.is_symlink() {
                let stash = if managed.contains(rel) {
                    work.path().join(rel)
                } else {
                    game.join(ORIGINALS).join(rel)
                };
                if stash.exists() || stash.is_symlink() {
                    return Err(format!(
                        "Existing backup at {}. Resolve this conflict before reinstalling.",
                        stash.display()
                    ));
                }
                fs::create_dir_all(stash.parent().unwrap()).map_err(|e| e.to_string())?;
                fs::rename(&target, &stash).map_err(|e| format!("Back up {rel}: {e}"))?;
                moved.push((target, stash));
            }
        }
        for (rel, src) in &files {
            let target = game.join(rel);
            fs::create_dir_all(target.parent().unwrap())
                .map_err(|e| format!("Create {rel}: {e}"))?;
            added.push(target.clone());
            fs::copy(src, target).map_err(|e| format!("Install {rel}: {e}"))?;
        }
        manifest.files = files.into_keys().collect();
        manifest.save(game)
    })();
    if let Err(e) = result {
        for path in added {
            let _ = fs::remove_file(path);
        }
        let mut failed = false;
        for (path, stash) in moved.into_iter().rev() {
            failed |= fs::rename(stash, path).is_err();
        }
        if failed {
            return Err(format!(
                "{e}. Recovery files retained at {}",
                work.keep().display()
            ));
        }
        return Err(e);
    }
    // Obsolete mod files can have a pre-install original too.
    for rel in managed
        .iter()
        .filter(|rel| manifest.files.binary_search(rel).is_err())
    {
        restore_original(game, rel)?;
    }
    Ok(())
}

fn restore_original(game: &Path, rel: &str) -> Result<(), String> {
    let original = game.join(ORIGINALS).join(rel);
    if original.exists() || original.is_symlink() {
        fs::rename(original, game.join(rel)).map_err(|e| format!("Restore {rel}: {e}"))?;
    }
    Ok(())
}

pub(super) async fn remove_manifest_files(
    game: &Path,
    manifest: &InstallManifest,
    rep: &Reporter,
) -> Result<(), String> {
    let mut removed = 0;
    for (index, rel) in manifest.files.iter().enumerate() {
        if protected(rel)
            || safe_rel_path(rel).is_none()
            || rel.eq_ignore_ascii_case("config/STServer.ini")
        {
            continue;
        }
        let path = game.join(rel);
        let result = (|| -> Result<(), String> {
            if path.is_symlink() || path.is_file() {
                fs::remove_file(&path).map_err(|e| format!("Remove {rel}: {e}"))?;
                removed += 1;
            }
            restore_original(game, rel)
        })();
        if let Err(e) = result {
            let mut remaining = manifest.clone();
            remaining.files.drain(..index);
            remaining.save(game)?;
            return Err(e);
        }
        for parent in path.ancestors().skip(1).take_while(|p| *p != game) {
            if fs::remove_dir(parent).is_err() {
                break;
            }
        }
    }
    rep.log(format!(
        "Removed {removed} files from the previous install."
    ))
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reinstalls_preserve_user_files_and_undo_restores_them() {
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        let client = root.path().join("client");
        let al = root.path().join("al");
        for dir in [&game, &client] {
            fs::create_dir_all(dir.join("config")).unwrap();
            fs::create_dir_all(dir.join("Data/scripts")).unwrap();
        }
        fs::create_dir_all(al.join("SKSE")).unwrap();
        let script = "Data/scripts/Trainer.pex";
        let ini = "config/STServer.ini";
        fs::write(game.join(script), "original").unwrap();
        fs::write(game.join(ini), "settings").unwrap();
        fs::write(client.join(ini), "defaults").unwrap();
        for version in ["1", "2"] {
            fs::write(client.join(script), version).unwrap();
            deploy(
                &game,
                &client,
                &al,
                &InstallManifest::load(&game),
                &mut InstallManifest::default(),
            )
            .unwrap();
            assert_eq!(fs::read_to_string(game.join(script)).unwrap(), version);
            assert_eq!(fs::read_to_string(game.join(ini)).unwrap(), "settings");
        }
        let (tx, _rx) = tokio::sync::mpsc::channel(10);
        remove_manifest_files(&game, &InstallManifest::load(&game), &Reporter::new(tx))
            .await
            .unwrap();
        assert_eq!(fs::read_to_string(game.join(script)).unwrap(), "original");
        assert_eq!(fs::read_to_string(game.join(ini)).unwrap(), "settings");
    }

    #[test]
    fn copy_failure_restores_previous_client_and_aborts_manifest() {
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        let client = root.path().join("client");
        let al = root.path().join("al");
        fs::create_dir_all(game.join("Data")).unwrap();
        fs::create_dir_all(client.join("Z")).unwrap();
        fs::create_dir_all(al.join("SKSE")).unwrap();
        fs::write(game.join("SkyrimTogether.exe"), b"working").unwrap();
        fs::write(game.join("Z"), b"already a file").unwrap();
        fs::write(client.join("SkyrimTogether.exe"), b"replacement").unwrap();
        fs::write(client.join("Z/more"), b"new").unwrap();
        let old = InstallManifest {
            files: vec!["SkyrimTogether.exe".into()],
            ..Default::default()
        };
        old.save(&game).unwrap();
        assert!(deploy(&game, &client, &al, &old, &mut InstallManifest::default()).is_err());
        assert_eq!(
            fs::read(game.join("SkyrimTogether.exe")).unwrap(),
            b"working"
        );
        assert_eq!(InstallManifest::load(&game).files, old.files);
    }

    #[test]
    fn executable_without_plugins_is_not_a_complete_client() {
        let root = tempfile::tempdir().unwrap();
        let client = root.path().join("SkyrimTogetherReborn");
        fs::create_dir(&client).unwrap();
        fs::write(client.join("SkyrimTogether.exe"), b"client").unwrap();
        assert!(prepare_data(&client).is_err());
    }
}
