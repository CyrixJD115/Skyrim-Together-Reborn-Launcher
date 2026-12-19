//! The "add a Steam game" launch mode: registers Skyrim Together Reborn as
//! its own entry in Steam's non-Steam shortcut list, complete with SteamGridDB
//! artwork — on Linux *and* Windows.
//!
//! The shortcut's `exe` is the generated launch script on Linux (never the
//! game exe, so Steam starts it natively while the script drives Proton with
//! the real Skyrim prefix, avoiding a second Proton prefix); on Windows it is
//! `SkyrimTogether.exe` itself.
//!
//! `shortcuts.vdf` must be edited while Steam is *not* running (Steam rewrites
//! the file from memory on exit), so edits are deferred until the user confirms a restart.

use std::path::{Path, PathBuf};

use crate::shortcuts_vdf::{self, ShortcutSpec};
use crate::str_install::Reporter;

pub const APP_NAME: &str = "Skyrim Together Reborn";

/// Identifies our entries when matching/removing: a stable substring of the
/// `exe` we register on this platform (Linux: the launch script; Windows: the
/// game exe).
#[cfg(all(unix, not(target_os = "macos")))]
pub const EXE_TAG: &str = "launch-skyrim-together.sh";
#[cfg(target_os = "windows")]
pub const EXE_TAG: &str = "SkyrimTogether.exe";
#[cfg(target_os = "macos")]
pub const EXE_TAG: &str = "launch-skyrim-together.sh";

/// Everything needed to (re)create the entry.
#[derive(Debug, Clone)]
pub struct EntryPlan {
    /// What Steam runs for this entry: the generated launch script on Linux,
    /// `SkyrimTogether.exe` on Windows.
    pub exe: PathBuf,
    pub steam_root: Option<PathBuf>,
    /// The Skyrim Special Edition folder — becomes `startdir`.
    pub start_dir: PathBuf,
    /// A PNG used for the shortcut's `icon` field (already written to disk).
    pub icon: PathBuf,
}

impl EntryPlan {
    /// The strings as they are stored in shortcuts.vdf (Steam quotes paths).
    pub fn spec(&self) -> ShortcutSpec {
        let quoted = |p: &PathBuf| format!("\"{}\"", p.display());
        ShortcutSpec {
            app_name: APP_NAME.to_string(),
            exe: quoted(&self.exe),
            start_dir: quoted(&self.start_dir),
            icon: if self.icon.as_os_str().is_empty() {
                String::new()
            } else {
                quoted(&self.icon)
            },
        }
    }
}

/// The entry plan for this machine's game folder (mode-independent exe pick).
pub fn plan_for(
    game_dir: &Path,
    steam_root: Option<PathBuf>,
    #[cfg_attr(not(all(unix, not(target_os = "macos"))), allow(unused_variables))]
    launch_script: Option<PathBuf>,
) -> EntryPlan {
    #[cfg(all(unix, not(target_os = "macos")))]
    let exe = launch_script.unwrap_or_else(|| game_dir.join("SkyrimTogether.exe"));
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let exe = game_dir.join("SkyrimTogether.exe");
    EntryPlan {
        exe,
        steam_root,
        start_dir: game_dir.to_path_buf(),
        icon: PathBuf::new(),
    }
}

/// Scope edits to the selected game’s Steam client.
fn user_config_dirs(selected: Option<&Path>) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for root in selected
        .map(|p| vec![p.to_path_buf()])
        .unwrap_or_else(crate::steam::steam_roots)
    {
        let Ok(entries) = std::fs::read_dir(root.join("userdata")) else {
            continue;
        };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let numeric = !name.is_empty()
                && name != "0"
                && name.bytes().all(|b| b.is_ascii_digit());
            if numeric && e.path().is_dir() {
                out.push(e.path().join("config"));
            }
        }
    }
    out
}

fn shortcuts_path(config_dir: &Path) -> PathBuf {
    config_dir.join("shortcuts.vdf")
}

/// Is the entry currently registered? Returns the stored app name / exe /
/// app id for the preflight checklist.
pub fn find_entry(root: Option<&Path>) -> Option<(String, String, u32)> {
    for dir in user_config_dirs(root) {
        let path = shortcuts_path(&dir);
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        if let Some(found) = shortcuts_vdf::find_matching(&bytes, APP_NAME, EXE_TAG) {
            return Some(found);
        }
    }
    None
}

/// Add or refresh the Steam entry and its artwork.
pub async fn ensure(plan: &EntryPlan, rep: &Reporter, warnings: &mut Vec<String>) {
    // Tests never touch a real Steam userdata folder.
    if cfg!(test) || std::env::var("STR_LAUNCHER_TEST_MODE").is_ok() {
        return;
    }
    let dirs = user_config_dirs(plan.steam_root.as_deref());
    if dirs.is_empty() {
        warnings.push(
            "No Steam userdata folder was found — the Steam game entry could not be created. \
             Steam may not have been logged in yet."
                .into(),
        );
        return;
    }

    if defer_if_running(plan, true, rep).await {
        return;
    }
    let spec = plan.spec();
    let app_id = spec.app_id();

    // Write the artwork next to each account's shortcuts.vdf (the icon copy
    // doubles as the shortcut's `icon` field target).
    let mut icon_path = PathBuf::new();
    for dir in &dirs {
        let grid = dir.join("grid");
        match crate::sgdb::write_artwork(&grid, app_id) {
            Ok(written) => {
                if icon_path.as_os_str().is_empty() {
                    if let Some(icon) = written.iter().find(|p| {
                        p.file_name()
                            .is_some_and(|n| n.to_string_lossy().ends_with("_icon.png"))
                    }) {
                        icon_path = icon.clone();
                    }
                }
            }
            Err(e) => warnings.push(format!("Steam artwork failed: {e}")),
        }
    }

    let spec = if icon_path.as_os_str().is_empty() {
        spec
    } else {
        let mut with_icon = plan.clone();
        with_icon.icon = icon_path;
        with_icon.spec()
    };

    enum Outcome {
        Created(PathBuf),
        Updated(PathBuf),
        Unchanged(PathBuf),
        Failed(PathBuf, String),
    }

    let results = {
        let mut results = Vec::new();
        for dir in &dirs {
            let path = shortcuts_path(dir);
            let outcome = match std::fs::read(&path) {
                Ok(bytes) => match shortcuts_vdf::upsert(&bytes, &spec) {
                    Ok(new_bytes) => {
                        if new_bytes != bytes {
                            match crate::paths::atomic_write(&path, &new_bytes) {
                                Ok(()) => Outcome::Updated(path),
                                Err(e) => Outcome::Failed(path, e),
                            }
                        } else {
                            Outcome::Unchanged(path)
                        }
                    }
                    Err(e) => Outcome::Failed(path, e),
                },
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    Outcome::Failed(path, e.to_string())
                }
                Err(_) => {
                    if let Err(e) = std::fs::create_dir_all(dir) {
                        Outcome::Failed(path, format!("create {}: {e}", dir.display()))
                    } else {
                        match crate::paths::atomic_write(
                            &path,
                            &shortcuts_vdf::serialize_file(std::slice::from_ref(&spec)),
                        ) {
                            Ok(()) => Outcome::Created(path),
                            Err(e) => Outcome::Failed(path, e),
                        }
                    }
                },
            };
            results.push(outcome);
        }
        results
    };

    let mut created = 0usize;
    let mut updated = 0usize;
    let mut ok = true;
    for outcome in results {
        match outcome {
            Outcome::Created(path) => {
                created += 1;
                rep.log(format!("Steam entry created in {}", path.display())).await;
            }
            Outcome::Updated(path) => {
                updated += 1;
                rep.log(format!("Steam entry refreshed in {}", path.display())).await;
            }
            Outcome::Unchanged(path) => {
                rep.log(format!("Steam entry already up to date in {}", path.display())).await;
            }
            Outcome::Failed(path, e) => {
                ok = false;
                warnings.push(format!("{}: {e}", path.display()));
            }
        }
    }

    if ok {
        rep.log(format!(
            "\"{APP_NAME}\" is now a Steam game (app id {app_id}, {created} created, \
             {updated} refreshed) with hero, grids, logo and icon artwork."
        ))
        .await;
    }
}

/// Remove the Steam entry and its artwork (used by Undo and by mode switches).
pub async fn remove(plan: &EntryPlan, rep: &Reporter) {
    // Tests never touch a real Steam userdata folder.
    if cfg!(test) || std::env::var("STR_LAUNCHER_TEST_MODE").is_ok() {
        return;
    }
    // Common case (launcher-replacement mode): nothing to do — skip the
    // Steam restart dance entirely.
    let root = plan.steam_root.as_deref();
    if find_entry(root).is_none() || defer_if_running(plan, false, rep).await {
        return;
    }
    let removed = {
        let mut removed = 0usize;
        let mut cleaned_grid_ids: Vec<(PathBuf, u32)> = Vec::new();
        for dir in user_config_dirs(root) {
            let path = shortcuts_path(&dir);
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            if let Ok((new_bytes, ids)) = shortcuts_vdf::remove_matching(&bytes, APP_NAME, EXE_TAG) {
                if !ids.is_empty() && crate::paths::atomic_write(&path, &new_bytes).is_ok() {
                    removed += ids.len();
                    for id in &ids {
                        cleaned_grid_ids.push((dir.clone(), *id));
                    }
                }
            }
        }
        for (dir, id) in &cleaned_grid_ids {
            crate::sgdb::remove_artwork(&dir.join("grid"), *id);
        }
        removed
    };

    if removed > 0 {
        rep.log(format!(
            "Removed {removed} Steam game entr{} and their artwork.",
            if removed == 1 { "y" } else { "ies" }
        ))
        .await;
    }
}

#[derive(Debug, Clone)]
pub struct ShortcutChange {
    pub plan: EntryPlan,
    pub add: bool,
}

async fn defer_if_running(plan: &EntryPlan, add: bool, rep: &Reporter) -> bool {
    if !crate::platform::native::is_steam_running() {
        return false;
    }
    rep.log("Steam is running. Shortcut changes are pending until a confirmed restart.")
        .await;
    let change = ShortcutChange {
        plan: plan.clone(),
        add,
    };
    let _ = rep
        .sender()
        .send(crate::str_install::Event::DeferredShortcut(change))
        .await;
    true
}

/// Combine pending Proton and shortcut edits into one confirmed restart.
/// Never edit the VDF files if Steam did not exit.
pub async fn apply_pending(
    shortcut: Option<ShortcutChange>,
    compat: Option<(PathBuf, String)>,
    rep: &Reporter,
) -> Result<(), String> {
    use crate::platform::native as plat;
    let root = compat.as_ref().map(|(root, _)| root.as_path()).or_else(|| {
        shortcut
            .as_ref()
            .and_then(|op| op.plan.steam_root.as_deref())
    });
    let running = plat::is_steam_running();
    if running {
        plat::shutdown_steam(root);
        for _ in 0..30 {
            if !plat::is_steam_running() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        }
        if plat::is_steam_running() {
            return Err(
                "Steam is still running. Close it completely, then retry the pending changes."
                    .into(),
            );
        }
    }
    let mut errors = Vec::new();
    if let Some((root, tool)) = &compat {
        if let Err(e) = crate::proton::select_compat_tool(root, crate::steam::SKYRIM_APPID, tool) {
            errors.push(e);
        }
    }
    if let Some(op) = &shortcut {
        if op.add {
            ensure(&op.plan, rep, &mut errors).await;
        } else {
            remove(&op.plan, rep).await;
        }
    }
    if running {
        plat::launch_steam(root);
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join("\n"))
    }
}
