//! `Plugins.txt` handling.
//!
//! Skyrim Together Reborn 1.8+ ships `SkyrimTogether.esp` and
//! `SkyrimTogetherQuestPatches.esp` which must be active, and its client
//! rejects any install whose loaded plugin list is not exactly the vanilla
//! set plus those two (the "not purely vanilla" dialog). We mirror that set:
//! Install writes the required entries in order, including `_ResourcePack.esl`
//! for builds that need an explicit entry. Skyrim can remove implicit entries
//! from Plugins.txt when it rewrites the list on exit.
//!
//! Recent game versions read the list from `%LOCALAPPDATA%\Skyrim Special
//! Edition`, older ones from `Documents\My Games\Skyrim Special Edition`, so
//! every existing candidate location is updated.

/// The plugin set the game loads besides the `SkyrimTogether*` esps, in load
/// order. STR's client (`DiscoveryService::IsDefaultModlist`) accepts only
/// this list plus the shipped esps, in exact order, nothing else.
pub const BASE_PLUGINS: [&str; 6] = ["Skyrim.esm", "Update.esm", "Dawnguard.esm", "HearthFires.esm", "Dragonborn.esm", "_ResourcePack.esl"];

/// Full Plugins.txt for a fresh install: Skyrim's own header comments, the
/// base set and the `SkyrimTogether*` esps, all active, in load order.
pub fn canonical_plugins_text(str_plugins: &[String]) -> String {
    let mut lines: Vec<String> = vec![
        "# This file is used by Skyrim to keep track of your downloaded content.".to_string(),
        "# Please do not modify this file.".to_string(),
    ];
    lines.extend(BASE_PLUGINS.iter().map(|p| format!("*{p}")));
    lines.extend(str_plugins.iter().map(|p| format!("*{p}")));
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Normalize required entries in the supplied order, enabling each exactly
/// once. Preserve unrelated entries so additional mods can be reported.
pub fn update_plugins_text(text: &mut String, ensure_active: &[String]) {
    // Rebuild required entries in canonical order, removing duplicates and
    // fixing existing entries that were in the wrong position. Preserve other
    // mods: the readiness check reports them instead of silently disabling them.
    let mut lines: Vec<String> = text.lines()
        .filter(|line| !ensure_active.iter().any(|p| plugin_name(line).eq_ignore_ascii_case(p)))
        .map(str::to_string)
        .collect();
    lines.extend(ensure_active.iter().map(|p| format!("*{p}")));
    *text = format!("{}\n", lines.join("\n"));
}

fn plugin_name(line: &str) -> &str {
    line.trim().trim_start_matches('\u{feff}').trim_start_matches('*').trim()
}

/// Reuse the spelling Wine is already using on a case-sensitive filesystem.
pub fn existing_child(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let exact = dir.join(name);
    if !exact.exists() {
        if let Ok(entries) = std::fs::read_dir(dir) {
            if let Some(entry) = entries
                .flatten()
                .find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(name))
            {
                return entry.path();
            }
        }
    }
    exact
}

/// Resolve a known, forward-slash separated asset path. Caller validates
/// paths coming from external manifests before using this helper.
pub fn resolve_file(root: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .fold(root.to_path_buf(), |dir, name| existing_child(&dir, name))
}

pub fn plugins_path(dir: &std::path::Path) -> std::path::PathBuf {
    existing_child(dir, "Plugins.txt")
}

/// Skyrim loads installed entries from Skyrim.ccc before Plugins.txt.
/// A missing or unreadable catalogue still requires the explicit entry.
pub fn implicit_resource_pack(game: &Path) -> bool {
    let pack = "_ResourcePack.esl";
    existing_child(&game.join("Data"), pack).is_file()
        && std::fs::read(existing_child(game, "Skyrim.ccc")).is_ok_and(|bytes| {
            String::from_utf8_lossy(&bytes).lines().any(|line| {
                line.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case(pack)
            })
        })
}

/// Validate active optional plugins. The five official masters load implicitly.
pub fn validate_plugins_text(
    text: &str,
    str_plugins: &[String],
    implicit_pack: bool,
) -> Result<(), String> {
    let active: Vec<&str> = text.lines()
        .map(|l| l.trim().trim_start_matches('\u{feff}'))
        .filter_map(|l| l.strip_prefix('*').map(str::trim))
        .filter(|p| !BASE_PLUGINS[..5].iter().any(|b| p.eq_ignore_ascii_case(b)))
        .collect();
    let pack = "_ResourcePack.esl";
    let explicit_pack = active.iter().any(|p| p.eq_ignore_ascii_case(pack));
    let required: Vec<&str> = std::iter::once(pack)
        .filter(|_| !implicit_pack || explicit_pack)
        .chain(str_plugins.iter().map(String::as_str)).collect();
    if active.len() == required.len() && active.iter().zip(&required).all(|(a,b)| a.eq_ignore_ascii_case(b)) {
        Ok(())
    } else {
        Err(format!("Active plugins differ from the recommended set/order. Expected: {}. Found: {}. Press Install to repair required entries; disable additional mods separately.", required.join(", "), active.join(", ")))
    }
}

pub const STR_PLUGINS: [&str; 2] = ["SkyrimTogether.esp", "SkyrimTogetherQuestPatches.esp"];

/// Only enable official plugins, never similarly named third-party mods.
pub fn find_str_plugins(data_dir: &std::path::Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(data_dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            if STR_PLUGINS.iter().any(|p| p.eq_ignore_ascii_case(&name)) && entry.path().is_file() {
                out.push(entry.file_name().to_string_lossy().to_string());
            }
        }
    }
    out.sort_by_key(|n| n.to_ascii_lowercase());
    out
}

use std::path::{Path, PathBuf};

/// The active game's profile. Keep GOG and Steam settings separate even if
/// both are installed on the same PC.
struct ProfilePaths {
    local: PathBuf,
    documents: Vec<PathBuf>,
}

fn profile_paths(game_dir: &Path) -> Option<ProfilePaths> {
    // Tests on either platform use a private prefix, never a real user profile.
    #[cfg(any(test, all(unix, not(target_os = "macos"))))]
    {
        let user = crate::steam::compat_dir_for(game_dir)?.join("pfx/drive_c/users/steamuser");
        let build = |base: &str| {
            existing_child(&user.join(base).join("My Games"), "Skyrim Special Edition")
        };
        Some(ProfilePaths {
            local: existing_child(&user.join("AppData/Local"), "Skyrim Special Edition"),
            documents: vec![build("Documents"), build("My Documents")],
        })
    }
    #[cfg(all(target_os = "windows", not(test)))]
    {
        let name = if crate::platform::windows::is_gog(game_dir) {
            "Skyrim Special Edition GOG"
        } else {
            "Skyrim Special Edition"
        };
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let documents = directories::UserDirs::new()
            .and_then(|d| d.document_dir().map(PathBuf::from))
            .or_else(|| home.as_ref().map(|h| h.join("Documents")))?;
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .or_else(|| home.map(|h| h.join("AppData/Local")))?;
        Some(ProfilePaths {
            local: local.join(name),
            documents: vec![documents.join("My Games").join(name)],
        })
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let _ = game_dir;
        None
    }
}

pub fn preferences_path(game_dir: &Path) -> Option<PathBuf> {
    profile_paths(game_dir)?
        .documents
        .iter()
        .map(|dir| existing_child(dir, "SkyrimPrefs.ini"))
        .find(|path| path.is_file())
}

pub fn candidate_game_profile_dirs(game_dir: &Path) -> Vec<PathBuf> {
    let Some(profile) = profile_paths(game_dir) else {
        return vec![];
    };
    let mut dirs = vec![profile.local];
    for dir in profile.documents {
        if dir.is_dir()
            && !dirs.iter().any(|p| {
                p.canonicalize()
                    .is_ok_and(|real| Some(real) == dir.canonicalize().ok())
            })
        {
            dirs.push(dir);
        }
    }
    dirs
}

pub fn primary_plugins_txt_path(game_dir: &Path) -> Option<PathBuf> {
    Some(plugins_path(&profile_paths(game_dir)?.local))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repairs_order_duplicates_and_inactive_entries_idempotently() {
        let required = vec!["_ResourcePack.esl".into(), "SkyrimTogether.esp".into(), "SkyrimTogetherQuestPatches.esp".into()];
        let mut text = "*SkyrimTogetherQuestPatches.esp\nSkyrimTogether.esp\n*_ResourcePack.esl\n*SkyrimTogether.esp\n".to_string();
        assert!(validate_plugins_text(&text, &required[1..], false).is_err());
        update_plugins_text(&mut text, &required);
        assert!(validate_plugins_text(&text, &required[1..], false).is_ok());
        let once = text.clone();
        update_plugins_text(&mut text, &required);
        assert_eq!(text, once);
        text.push_str("*OtherMod.esp\n");
        assert!(validate_plugins_text(&text, &required[1..], false).is_err());
    }

    #[test]
    fn inactive_or_missing_required_plugin_is_not_ready() {
        let required = vec!["SkyrimTogether.esp".into(), "SkyrimTogetherQuestPatches.esp".into()];
        assert!(validate_plugins_text("*_ResourcePack.esl\nSkyrimTogether.esp\n*SkyrimTogetherQuestPatches.esp\n", &required, false).is_err());
        assert!(validate_plugins_text("*SkyrimTogether.esp\n*SkyrimTogetherQuestPatches.esp\n", &required, false).is_err());
    }

    #[test]
    fn enables_str_plugin() {
        let mut text = "*Skyrim.esm\nUpdate.esm\nDawnguard.esm\n".to_string();
        update_plugins_text(
            &mut text,
            &["SkyrimTogether.esp".to_string(), "Dawnguard.esm".to_string()],
        );
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "*Skyrim.esm");
        assert_eq!(lines[1], "Update.esm");
        assert_eq!(lines[2], "*SkyrimTogether.esp");
        assert_eq!(lines[3], "*Dawnguard.esm");
    }

    #[test]
    fn base_plugins_load_before_together_esps() {
        let mut text =
            "*Skyrim.esm\n*Update.esm\n*SkyrimTogether.esp\n*SkyrimTogetherQuestPatches.esp\n"
                .to_string();
        update_plugins_text(&mut text, &["_ResourcePack.esl".to_string(), "SkyrimTogether.esp".to_string(), "SkyrimTogetherQuestPatches.esp".to_string()]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[2], "*_ResourcePack.esl");
        assert_eq!(lines[3], "*SkyrimTogether.esp");
        assert_eq!(lines[4], "*SkyrimTogetherQuestPatches.esp");
    }

    #[test]
    fn canonical_text_matches_str_expected_list() {
        let text = canonical_plugins_text(&[
            "SkyrimTogether.esp".to_string(),
            "SkyrimTogetherQuestPatches.esp".to_string(),
        ]);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[2], "*Skyrim.esm");
        assert_eq!(lines[3], "*Update.esm");
        assert_eq!(lines[4], "*Dawnguard.esm");
        assert_eq!(lines[5], "*HearthFires.esm");
        assert_eq!(lines[6], "*Dragonborn.esm");
        assert_eq!(lines[7], "*_ResourcePack.esl");
        assert_eq!(lines[8], "*SkyrimTogether.esp");
        assert_eq!(lines[9], "*SkyrimTogetherQuestPatches.esp");
    }
}
