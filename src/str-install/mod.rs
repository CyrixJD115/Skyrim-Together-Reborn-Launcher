//! The automated install pipeline.
//!
//! Implements the documented setup flow without any external mod manager:
//!
//! 1. Validate the Skyrim Special Edition install.
//! 2. Download Address Library (All in One) and Skyrim Together Reborn from
//!    Nexus Mods (or use offline archives), with caching and resume.
//! 3. Extract and merge the files into the game folder, tracking everything in
//!    a manifest for clean updates and undo.
//! 4. Back up and remove the bundled Creation Club content (known to break
//!    STR multiplayer).
//! 5. Enable the official client and quest patch plugins in the game profile.
//! 6. Platform configuration:
//!    - Windows: STR's registry keys (skips the "select SkyrimSE.exe" dialog).
//!      Register the optional Steam library shortcut.
//!    - Linux: GE-Proton install + selection in Steam, launcher replacement,
//!      protonfixes, Proton-prefix registry keys and a standalone launch
//!      script + desktop entry (see [`linux_setup`]).
//!
//! Supporting submodules: [`reporter`] (progress events), [`files`]
//! (archive-root discovery, merging, manifest removal) and [`undo`].

mod files;
#[cfg(all(unix, not(target_os = "macos")))]
mod linux_setup;
mod reporter;
mod undo;

pub use reporter::{Event, Reporter};
#[cfg(all(unix, not(target_os = "macos")))]
pub use reporter::ThrottledProgress;

use std::path::{Path, PathBuf};

use tokio::sync::mpsc;

use crate::archive;
use crate::cc_clean;
use crate::config::{Config, InstallManifest, LaunchMode, NEXUS_ADDRESS_LIBRARY, NEXUS_STR};
use crate::nexus::{ModFile, NexusClient};
use crate::pe_version;
#[cfg(target_os = "windows")]
use crate::platform;
use crate::paths::atomic_write;
use crate::plugins;

#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct InstallSummary {
    pub str_version: Option<String>,
    pub address_library_version: Option<String>,
    pub game_version: Option<String>,
    pub cc_removed: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Clone)]
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct Params {
    pub game_dir: PathBuf,
    pub steam_root: Option<PathBuf>,
    pub nexus_key: String,
    /// Offline mode: path to a manually downloaded STR archive.
    pub offline_str: Option<PathBuf>,
    /// Offline mode: path to a manually downloaded Address Library archive.
    pub offline_al: Option<PathBuf>,
    pub proton_tool: String,
    pub clean_cc: bool,
    pub launch_mode: LaunchMode,
    pub dirs: crate::paths::AppDirs,
    /// Where CC backups go (kept next to the game library to stay on the same
    /// filesystem, so `mv` stays instant).
    pub cc_backup_dir: PathBuf,
}

pub const TOTAL_STEPS: usize = 9;

pub async fn run(params: Params, tx: mpsc::Sender<Event>) {
    let rep = Reporter::new(tx);
    rep.done(run_inner(&params, &rep).await).await;
}

async fn run_inner(params: &Params, rep: &Reporter) -> Result<InstallSummary, String> {
    let game_dir = &params.game_dir;
    let mut warnings = Vec::new();
    let runtime = validate_game(params, rep).await?;
    let ((str_archive, str_meta), (al_archive, al_meta)) =
        fetch_archives(params, rep, runtime.client).await?;
    let staging = tempfile::tempdir_in(&params.dirs.staging)
        .map_err(|e| format!("Create staging folder: {e}"))?;
    let (str_root, al_root, extracted_version) = extract_archives(
        staging.path(),
        rep,
        str_archive.as_ref(),
        al_archive.as_ref(),
    )
    .await?;

    rep.step("Checking client and Address Library compatibility", 4)
        .await;
    files::prepare_data(&str_root)?;
    let library_path = runtime.address_library(&al_root)?;
    let target = crate::runtime::client_target(&str_root.join("SkyrimTogether.exe"));
    runtime.validate_client(target)?;
    if target.is_none() && str_meta.is_none() {
        warnings.push(format!(
            "Could not identify the offline client target. Confirm you chose {}.",
            runtime.client.instructions()
        ));
    }
    if game_dir.join("Data/SkyrimTogetherReborn").is_dir() {
        warnings.push(
            "Another Skyrim Together deployment exists in Data. Disable it in your mod manager."
                .into(),
        );
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    linux_setup::ensure_proton(params, rep).await?;

    let al_version = al_meta.as_ref().map(mod_version_label).or_else(|| {
        let hash = crate::manifest::sha256_file(&library_path).ok()?;
        let rel = format!("Data/SKSE/Plugins/{}", runtime.library_file());
        crate::manifest::embedded()
            .address_library
            .versions
            .iter()
            .find_map(|(label, v)| {
                v.files
                    .get(&rel)
                    .filter(|f| f.sha256 == hash)
                    .map(|_| label.clone())
            })
    });
    let str_version_label = str_meta
        .as_ref()
        .map(mod_version_label)
        .or(extracted_version);
    crate::checks::client_resources(&str_root)?;
    let old = InstallManifest::load(game_dir);
    let mut manifest = InstallManifest {
        str_version: str_version_label.clone(),
        str_file_id: str_meta.as_ref().map(|m| m.file_id),
        address_library_version: al_version.clone(),
        address_library_file_id: al_meta.as_ref().map(|m| m.file_id),
        installed_at: crate::paths::unix_now(),
        ..Default::default()
    };
    rep.step("Installing Skyrim Together Reborn", 5).await;
    files::deploy(game_dir, &str_root, &al_root, &old, &mut manifest)?;
    rep.log(format!("Installed {} files.", manifest.files.len()))
        .await;
    let cc_removed = clean_creation_club(params, rep, game_dir, &mut warnings).await;
    enable_plugins(params, rep, &game_dir.join("Data")).await?;
    verify_against_manifest(params, rep, runtime, &manifest, &mut warnings).await;
    manifest.registry_keys = configure_platform(params, rep, &mut warnings).await?;
    manifest.save(game_dir)?;
    let game_version = Some(format!("{}.0", runtime.runtime));
    Ok(InstallSummary {
        str_version: str_version_label,
        address_library_version: al_version,
        game_version,
        cc_removed,
        warnings,
    })
}

/// Update the stored profile after a successful install.
pub fn apply_summary_to_profile(cfg: &mut Config, summary: &InstallSummary, manifest: &InstallManifest) {
    let p = cfg.active_mut();
    p.installed_str_version = summary.str_version.clone();
    p.installed_str_file_id = manifest.str_file_id;
    p.installed_al_version = summary.address_library_version.clone();
    p.installed_al_file_id = manifest.address_library_file_id;
}

// ---------------------------------------------------------------------------
// Step 0: validate
// ---------------------------------------------------------------------------

/// Fail before changing the launcher or the profile. Steam needs to run
/// unmodified once to initialize the INIs and Proton prefix.
async fn validate_game(
    params: &Params,
    rep: &Reporter,
) -> Result<&'static crate::manifest::GameVersionRow, String> {
    rep.step("Validating Skyrim Special Edition", 0).await;
    let dir = &params.game_dir;
    if !dir.join("SkyrimSE.exe").is_file() {
        return Err(format!(
            "SkyrimSE.exe was not found in {}. Select the game folder in Settings.",
            dir.display()
        ));
    }
    let runtime = crate::runtime::detect(dir)?;
    rep.log(format!(
        "Skyrim {} · {}",
        runtime.runtime,
        runtime.client.instructions()
    ))
    .await;
    crate::checks::base_files(dir)?;
    crate::checks::first_run(dir)?;
    std::fs::create_dir_all(&params.dirs.staging).map_err(|e| e.to_string())?;
    Ok(runtime)
}

// ---------------------------------------------------------------------------
// Steps 1-2: downloads
// ---------------------------------------------------------------------------

/// `(archive path, Nexus metadata when downloaded online)`.
type Fetch = (Option<PathBuf>, Option<ModFile>);

/// How and what to fetch for one mod during steps 1-2.
struct FetchSpec<'a> {
    mod_id: u64,
    target: crate::runtime::Client,
    offline: Option<&'a PathBuf>,
    downloads_dir: &'a Path,
    step_index: usize,
    step_label: &'static str,
    progress_label: &'static str,
    /// Name used in success/error logs ("Address Library", "Skyrim Together Reborn").
    display_name: &'static str,
    /// Short name used in offline-mode logs ("Address Library", "STR").
    offline_label: &'static str,
}

/// Download both mods (or pick up the offline archives), returning
/// `(str, address library)` results.
async fn fetch_archives(
    params: &Params,
    rep: &Reporter,
    target: crate::runtime::Client,
) -> Result<(Fetch, Fetch), String> {
    let client = NexusClient::new(&params.nexus_key);
    let al = fetch_archive(
        &client,
        rep,
        FetchSpec {
            target,
            mod_id: NEXUS_ADDRESS_LIBRARY,
            offline: params.offline_al.as_ref(),
            downloads_dir: &params.dirs.downloads,
            step_index: 1,
            step_label: "Downloading Address Library (All in One)",
            progress_label: "Downloading Address Library",
            display_name: "Address Library",
            offline_label: "Address Library",
        },
    )
    .await?;
    let str = fetch_archive(
        &client,
        rep,
        FetchSpec {
            target,
            mod_id: NEXUS_STR,
            offline: params.offline_str.as_ref(),
            downloads_dir: &params.dirs.downloads,
            step_index: 2,
            step_label: "Downloading Skyrim Together Reborn",
            progress_label: "Downloading Skyrim Together Reborn",
            display_name: "Skyrim Together Reborn",
            offline_label: "STR",
        },
    )
    .await?;
    Ok((str, al))
}

/// Download the matching file or use the offline archive.
async fn fetch_archive(
    client: &NexusClient,
    rep: &Reporter,
    spec: FetchSpec<'_>,
) -> Result<Fetch, String> {
    if let Some(path) = spec.offline {
        rep.log(format!(
            "Offline mode: using {} archive {}",
            spec.offline_label,
            path.display()
        ))
        .await;
        return Ok((Some(path.clone()), None));
    }
    rep.step(spec.step_label, spec.step_index).await;
    let mut prog = rep.progress_fn(spec.progress_label.to_string());
    let (path, meta) = client
        .download_file(
            "skyrimspecialedition",
            spec.mod_id,
            spec.target,
            spec.downloads_dir,
            &mut |d, t| prog.send(d, t),
        )
        .await
        .map_err(|e| format!("{} download failed:\n{e}", spec.display_name))?;
    rep.log(format!(
        "{}: {} (v{}, {:.1} MiB)",
        spec.display_name,
        meta.name,
        meta.mod_version,
        crate::paths::file_size(&path) as f64 / 1048576.0
    ))
    .await;
    Ok((Some(path), Some(meta)))
}

/// Use the selected file version before the parent mod version.
fn mod_version_label(m: &ModFile) -> String {
    if m.version.is_empty() {
        m.mod_version.clone()
    } else {
        m.version.clone()
    }
}

// ---------------------------------------------------------------------------
// Step 3: extract
// ---------------------------------------------------------------------------

/// Extract both archives into staging. Returns the STR archive root, the
/// Address Library root and the SkyrimTogether.exe version read from the PE.
async fn extract_archives(
    staging: &Path,
    rep: &Reporter,
    str_archive: Option<&PathBuf>,
    al_archive: Option<&PathBuf>,
) -> Result<(PathBuf, PathBuf, Option<String>), String> {
    rep.step("Extracting archives", 3).await;
    let str_stage = staging.join("str");
    let al_stage = staging.join("address-library");
    std::fs::create_dir_all(&str_stage).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&al_stage).map_err(|e| e.to_string())?;

    let str_path = str_archive.ok_or("no Skyrim Together Reborn archive available")?;
    let mut prog = rep.progress_fn("Extracting Skyrim Together Reborn".to_string());
    archive::extract_zip(str_path, &str_stage, &mut |d, t| prog.send(d, t))?;
    let str_root = files::find_str_root(&str_stage).ok_or_else(|| {
        format!(
            "{} does not look like a Skyrim Together Reborn archive (no SkyrimTogether.exe).\n\
             Download it from nexusmods.com/skyrimspecialedition/mods/69993 (Files tab).",
            str_path.display()
        )
    })?;
    let str_version = pe_version::str_version(&str_root.join("SkyrimTogether.exe"));

    let al_path = al_archive.ok_or("no Address Library archive available")?;
    let mut prog = rep.progress_fn("Extracting Address Library".to_string());
    archive::extract_zip(al_path, &al_stage, &mut |d, t| prog.send(d, t))?;
    let al_root = files::find_al_root(&al_stage).ok_or_else(|| {
        format!(
            "{} does not look like an Address Library archive (no SKSE folder).\n\
             Download the latest \"All in one\" file from nexusmods.com/skyrimspecialedition/mods/32444.",
            al_path.display()
        )
    })?;

    Ok((str_root, al_root, str_version))
}

// ---------------------------------------------------------------------------
// Step 6: Creation Club cleanup
// ---------------------------------------------------------------------------

/// Back up (or skip) the bundled Creation Club content; returns the names of
/// the files moved.
async fn clean_creation_club(
    params: &Params,
    rep: &Reporter,
    game_dir: &Path,
    warnings: &mut Vec<String>,
) -> Vec<String> {
    if params.clean_cc {
        rep.step("Cleaning bundled Creation Club content", 6).await;
        match cc_clean::backup_cc(game_dir, &params.cc_backup_dir) {
            Ok(moved) if moved.is_empty() => {
                rep.log("No bundled Creation Club content found — nothing to remove.").await;
                Vec::new()
            }
            Ok(moved) => {
                rep.log(format!(
                    "Backed up and removed {} CC files (Survival Mode, Fishing, ...). They can be \
                     restored with \"Undo\" or Steam's file verification.",
                    moved.len()
                ))
                .await;
                moved
            }
            Err(e) => {
                warnings.push(format!("CC cleanup failed: {e}"));
                Vec::new()
            }
        }
    } else {
        rep.step("Skipping Creation Club cleanup (disabled)", 6).await;
        if cc_clean::cc_present(game_dir) {
            warnings.push(
                "Bundled Creation Club content is installed and cleanup is disabled — this is a \
                 common cause of crashes in multiplayer.".into(),
            );
        }
        Vec::new()
    }
}

// ---------------------------------------------------------------------------
// Manifest verification
// ---------------------------------------------------------------------------

/// Verify the freshly installed key files against the version manifest
/// (fetched fresh when the network allows, embedded copy otherwise). A
/// mismatch is surfaced as a warning here and as a checklist failure after
/// the install; an unknown version is simply unverifiable.
async fn verify_against_manifest(
    params: &Params,
    rep: &Reporter,
    runtime: &crate::manifest::GameVersionRow,
    installed: &InstallManifest,
    warnings: &mut Vec<String>,
) {
    let (manifest, source) = if params.offline_al.is_some() && params.offline_str.is_some() {
        (crate::manifest::embedded().clone(), "embedded")
    } else {
        crate::manifest::latest().await
    };
    let versions = crate::manifest::fingerprints(
        &manifest,
        runtime,
        installed.str_version.as_deref(),
        installed.str_file_id,
        installed.address_library_version.as_deref(),
    );
    if versions.is_empty() {
        rep.log("No matching archive fingerprints. Only the runtime and file layout were checked.")
            .await;
        return;
    }
    rep.log(format!("Checking known file hashes ({source} manifest)…"))
        .await;
    let problems = crate::manifest::issues(&versions, &params.game_dir, false);
    if problems.is_empty() {
        rep.log("All checked files match their fingerprints.").await;
    } else {
        warnings.extend(problems.iter().map(|p| format!("File integrity: {p}")));
    }
}

// ---------------------------------------------------------------------------
// Step 7: Plugins.txt
// ---------------------------------------------------------------------------

/// Always repair the primary profile, even if a legacy list already exists.
/// Read/write errors must fail installation rather than report false success.
async fn enable_plugins(params: &Params, rep: &Reporter, data_dir: &Path) -> Result<(), String> {
    rep.step("Enabling Skyrim Together plugins", 7).await;
    let str_plugins = plugins::find_str_plugins(data_dir);
    let mut ensure: Vec<String> = plugins::BASE_PLUGINS.iter().map(|p| p.to_string()).collect();
    ensure.extend(str_plugins.iter().cloned());
    let primary = plugins::primary_plugins_txt_path(&params.game_dir)
        .ok_or("Cannot locate Skyrim's primary Plugins.txt")?;
    let mut paths: Vec<_> = plugins::candidate_game_profile_dirs(&params.game_dir)
        .iter().map(|dir| plugins::plugins_path(dir))
        .filter(|path| path.is_file()).collect();
    if !paths.contains(&primary) {
        paths.push(primary);
    }
    for path in paths {
        let mut text = if path.exists() {
            std::fs::read_to_string(&path).map_err(|e| format!("Read {}: {e}", path.display()))?
        } else {
            plugins::canonical_plugins_text(&str_plugins)
        };
        plugins::update_plugins_text(&mut text, &ensure);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        atomic_write(&path, text.as_bytes()).map_err(|e| format!("Write {}: {e}", path.display()))?;
        rep.log(format!("Updated {}", path.display())).await;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Step 8: platform configuration
// ---------------------------------------------------------------------------

/// Platform launch integration. Returns the registry key paths written (on
/// Windows, for the install manifest so Undo reverts exactly what was set).
///
/// Windows: STR registry keys so SkyrimTogether finds SkyrimSE.exe (no file
/// picker dialog) plus a "Skyrim Together Reborn" Steam library entry with
/// artwork. Linux: the full GE-Proton / launcher-replacement / Steam-entry
/// setup ([`linux_setup::configure_linux`]).
async fn configure_platform(params: &Params, rep: &Reporter, warnings: &mut Vec<String>) -> Result<Vec<String>, String> {
    rep.step("Configuring launch integration", 8).await;
    #[cfg(target_os = "windows")]
    {
        if cfg!(test) || std::env::var_os("STR_LAUNCHER_TEST_MODE").is_some() {
            return Ok(Vec::new());
        }
        let game_dir = &params.game_dir;
        platform::native::write_str_registry(game_dir)
            .map_err(|e| format!("writing STR registry keys failed: {e}"))?;
        rep.log("Registry keys written (SkyrimTogether will find SkyrimSE.exe automatically).")
            .await;

        // The Steam library entry works the same way as on Linux, minus the
        // Proton launch script (Steam runs SkyrimTogether.exe directly).
        let plan = crate::steam_entry::plan_for(game_dir, params.steam_root.clone(), None);
        crate::steam_entry::ensure(&plan, rep, warnings).await;
        Ok(vec![platform::native::STR_REGISTRY_KEY.to_string()])
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        linux_setup::configure_linux(params, rep, warnings).await?;
        Ok(Vec::new())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = (params, rep, warnings);
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------------------
// Undo / uninstall
// ---------------------------------------------------------------------------

pub async fn undo(params: Params, tx: mpsc::Sender<Event>) {
    let rep = Reporter::new(tx);
    rep.done(undo::undo_inner(&params, &rep).await.map(|_| InstallSummary::default()))
        .await;
}

/// Quick status probe used by the UI.
pub struct StatusProbe {
    pub managed: bool,
    pub str_version: Option<String>,
    pub al_version: Option<String>,
    pub cc_present: bool,
}

pub fn probe(game_dir: &Path) -> StatusProbe {
    let manifest = InstallManifest::load(game_dir);
    StatusProbe {
        managed: !manifest.files.is_empty(),
        str_version: manifest
            .str_version
            .or_else(|| pe_version::str_version(&game_dir.join("SkyrimTogether.exe"))),
        al_version: manifest.address_library_version,
        cc_present: cc_clean::cc_present(game_dir),
    }
}

#[cfg(test)]
pub(crate) fn fixture_game(game: &Path) {
    let data = game.join("Data");
    std::fs::create_dir_all(&data).unwrap();
    for name in plugins::BASE_PLUGINS
        .into_iter()
        .chain(["_ResourcePack.bsa"])
    {
        std::fs::write(data.join(name), b"game").unwrap();
    }
    std::fs::write(
        game.join("SkyrimSE.exe"),
        crate::pe_version::tests::synthetic_game(),
    )
    .unwrap();
    let pfx = crate::steam::compat_dir_for(game).unwrap().join("pfx");
    let documents = pfx.join("drive_c/users/steamuser/Documents/My Games/Skyrim Special Edition");
    std::fs::create_dir_all(&documents).unwrap();
    std::fs::write(
        documents.join("SkyrimPrefs.ini"),
        b"[MAIN]\r\nbGamepadEnable=1\r\n",
    )
    .unwrap();
    std::fs::write(pfx.join("user.reg"), b"WINE REGISTRY Version 2\n").unwrap();
}

#[cfg(test)]
pub(crate) fn make_zip(path: &Path, files: &[(&str, &[u8])]) {
    use std::io::Write;
    let file = std::fs::File::create(path).unwrap();
    let mut zw = zip::ZipWriter::new(file);
    let mut entries = files.to_vec();
    if files
        .iter()
        .any(|(name, _)| name.ends_with("SkyrimTogether.exe"))
    {
        for resource in [
            "SkyrimTogetherReborn/TPProcess.exe",
            "SkyrimTogetherReborn/EarlyLoad.dll",
            "SkyrimTogetherReborn/libcef.dll",
            "SkyrimTogetherReborn/resources.pak",
            "SkyrimTogetherReborn/UI/index.html",
            "SkyrimTogetherReborn/UI/main.js",
            "scripts/SkyrimTogetherVerifyLaunchScript.pex",
        ] {
            if !entries.iter().any(|(name, _)| *name == resource) {
                entries.push((resource, b"fixture"));
            }
        }
    }
    for (name, content) in entries {
        zw.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zw.write_all(content).unwrap();
    }
    zw.finish().unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_params(root: &std::path::Path) -> Params {
        Params {
            game_dir: root.join("steamapps/common/Skyrim Special Edition"),
            // A fake Steam root keeps the pipeline hermetic: the launch-script
            // step resolves its Proton tool inside this root instead of the
            // host's real Steam install.
            steam_root: Some(root.join("steam")),
            nexus_key: String::new(),
            offline_str: None,
            offline_al: None,
            proton_tool: crate::steam::DEFAULT_PROTON_TOOL.to_string(),
            clean_cc: true,
            launch_mode: LaunchMode::LauncherReplacement,
            dirs: crate::paths::AppDirs {
                config: root.join("app/config"),
                data: root.join("app/data"),
                downloads: root.join("app/downloads"),
                staging: root.join("app/staging"),
                cc_backup: root.join("app/cc-backup"),
                scripts: root.join("app/scripts"),
                logs: root.join("app/logs"),
            },
            cc_backup_dir: root.join("steamapps/str-cc-backup"),
        }
    }

    /// End-to-end: offline install into a fake game folder, with a bundled CC
    /// file present. Verifies extraction, merging, manifest, CC backup and
    /// Plugins.txt handling.
    #[tokio::test]
    async fn offline_install_pipeline() {
        let root = std::env::temp_dir().join(format!("str-e2e-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        // Fake game install.
        let game = root.join("steamapps/common/Skyrim Special Edition");
        std::fs::create_dir_all(game.join("Data")).unwrap();
        fixture_game(&game);
        std::fs::write(game.join("SkyrimSELauncher.exe"), b"launcher").unwrap();
        std::fs::write(game.join("Data/Skyrim.esm"), b"skyrim").unwrap();
        std::fs::write(game.join("Data/ccBGSSSE001-Fish.esm"), b"fish").unwrap();

        // The game has been launched: a Plugins.txt exists in the Proton prefix.
        let profile = root
            .join("steamapps/compatdata/489830/pfx/drive_c/users/steamuser")
            .join("Documents/My Games/Skyrim Special Edition");
        std::fs::create_dir_all(&profile).unwrap();
        std::fs::write(profile.join("Plugins.txt"), "*Skyrim.esm\nDawnguard.esm\n").unwrap();

        // Offline archives: STR ships a wrapper folder, Address Library does not.
        let str_zip = root.join("str.zip");
        make_zip(
            &str_zip,
            &[
                ("SkyrimTogetherReborn/SkyrimTogether.exe", b"st-exe"),
                ("SkyrimTogether.esp", b"esp"),
                ("SkyrimTogetherQuestPatches.esp", b"patch"),
                ("scripts/SkyrimTogetherVerifyLaunchScript.pex", b"script"),
                ("meshes/Interface/logo/logo.nif", b"logo"),
                (
                    "SkyrimTogetherRebornBehaviors/Bear/Vanilla__int.txt",
                    b"behavior",
                ),
                (
                    "SkyrimTogetherReborn/Data/SKSE/Plugins/SkyrimTogether.dll",
                    b"dll",
                ),
                ("SkyrimTogetherReborn/resources/shaders.bin", b"shaders"),
            ],
        );
        let al_zip = root.join("al.zip");
        make_zip(
            &al_zip,
            &[(
                "SKSE/Plugins/versionlib-1-7-104-0.bin",
                &crate::runtime::test_library(),
            )],
        );

        let mut params = test_params(&root);
        std::fs::create_dir_all(&params.dirs.downloads).unwrap();
        // Fake GE-Proton tool so the pipeline never downloads or needs a real
        // compatibility-tool install.
        let fake_proton = root
            .join("steam/compatibilitytools.d")
            .join(crate::steam::DEFAULT_PROTON_TOOL);
        std::fs::create_dir_all(&fake_proton).unwrap();
        std::fs::write(fake_proton.join("proton"), b"#!/bin/sh\n").unwrap();
        params.offline_str = Some(str_zip.clone());
        params.offline_al = Some(al_zip.clone());

        let summary = run_and_wait(params.clone())
            .await
            .expect("pipeline should succeed");
        crate::checks::validate_launch(&game).unwrap();
        assert_eq!(summary.cc_removed, vec!["ccBGSSSE001-Fish.esm".to_string()]);

        // Files landed in the game folder.
        assert_eq!(std::fs::read(game.join("SkyrimTogether.exe")).unwrap(), b"st-exe");
        assert_eq!(std::fs::read(game.join("Data/SkyrimTogether.esp")).unwrap(), b"esp");
        assert_eq!(std::fs::read(game.join("Data/SKSE/Plugins/SkyrimTogether.dll")).unwrap(), b"dll");
        assert_eq!(
            std::fs::read(game.join("Data/SKSE/Plugins/versionlib-1-7-104-0.bin")).unwrap(),
            crate::runtime::test_library()
        );
        assert_eq!(
            std::fs::read(game.join("resources/shaders.bin")).unwrap(),
            b"shaders"
        );

        for path in [
            "scripts/SkyrimTogetherVerifyLaunchScript.pex",
            "meshes/Interface/logo/logo.nif",
            "SkyrimTogetherRebornBehaviors/Bear/Vanilla__int.txt",
        ] {
            assert!(game.join("Data").join(path).is_file());
        }
        assert!(crate::input::status(&game)
            .unwrap()
            .starts_with("Controller enabled"));
        let bad = root.join("bad.zip");
        make_zip(&bad, &[("SKSE/Plugins/versionlib-1-6-1170-0.bin", b"old")]);
        let mut wrong = params.clone();
        wrong.offline_al = Some(bad);
        assert!(run_and_wait(wrong)
            .await
            .unwrap_err()
            .contains("versionlib-1-7-104-0.bin"));
        assert_eq!(
            std::fs::read(game.join("SkyrimTogether.exe")).unwrap(),
            b"st-exe"
        );

        // CC file was moved to the backup folder, not deleted.
        assert!(!game.join("Data/ccBGSSSE001-Fish.esm").exists());
        assert_eq!(
            std::fs::read(root.join("steamapps/str-cc-backup/ccBGSSSE001-Fish.esm")).unwrap(),
            b"fish"
        );

        // Plugins.txt: STR plugin enabled, others untouched.
        let plugins_txt = std::fs::read_to_string(profile.join("Plugins.txt")).unwrap();
        assert!(plugins_txt.contains("*Skyrim.esm"));
        assert!(plugins_txt.contains("Dawnguard.esm"));
        assert!(plugins_txt.contains("*SkyrimTogether.esp"));

        // Manifest records the install.
        let manifest = InstallManifest::load(&game);
        assert!(manifest.files.iter().any(|f| f == "SkyrimTogether.exe"));
        assert!(manifest
            .files
            .iter()
            .any(|f| f == "Data/SKSE/Plugins/versionlib-1-7-104-0.bin"));

        // Launcher replacement symlink exists and points at SkyrimTogether.exe.
        #[cfg(unix)]
        {
            let link = std::fs::read_link(game.join("SkyrimSELauncher.exe")).unwrap();
            assert_eq!(link, std::path::Path::new("SkyrimTogether.exe"));
            assert!(game.join("_SkyrimSELauncher.exe").is_file());
        }

        // Second install (update) must not duplicate or fail.
        let _ = std::fs::remove_file(&str_zip);
        let str_zip2 = root.join("str2.zip");
        make_zip(
            &str_zip2,
            &[
                ("SkyrimTogetherReborn/SkyrimTogether.exe", b"st-exe-v2"),
                ("SkyrimTogether.esp", b"esp"),
                ("SkyrimTogetherQuestPatches.esp", b"patch"),
            ],
        );
        let mut params2 = params;
        params2.offline_str = Some(str_zip2);
        params2.offline_al = Some(al_zip);
        run_and_wait(params2).await.expect("update install should succeed");
        assert_eq!(std::fs::read(game.join("SkyrimTogether.exe")).unwrap(), b"st-exe-v2");

        let _ = std::fs::remove_dir_all(&root);
    }

    /// Install into an initialized profile with no Plugins.txt anywhere, so
    /// the pipeline must create a canonical one (base set + `_ResourcePack.esl`
    /// + the shipped esps, in STR's expected order) instead of relying on the
    /// game's first run.
    #[tokio::test]
    async fn install_creates_plugins_txt_when_missing() {
        let root = std::env::temp_dir().join(format!("str-e2e-new-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let game = root.join("steamapps/common/Skyrim Special Edition");
        std::fs::create_dir_all(game.join("Data")).unwrap();
        fixture_game(&game);
        std::fs::write(game.join("Data/Skyrim.esm"), b"skyrim").unwrap();

        let str_zip = root.join("str.zip");
        make_zip(
            &str_zip,
            &[
                ("SkyrimTogetherReborn/SkyrimTogether.exe", b"st-exe"),
                ("SkyrimTogetherReborn/Data/SkyrimTogether.esp", b"esp"),
                ("SkyrimTogetherReborn/Data/SkyrimTogetherQuestPatches.esp", b"qp"),
            ],
        );
        let al_zip = root.join("al.zip");
        make_zip(
            &al_zip,
            &[(
                "SKSE/Plugins/versionlib-1-7-104-0.bin",
                &crate::runtime::test_library(),
            )],
        );

        let mut params = test_params(&root);
        let fake_proton = root.join("steam/compatibilitytools.d").join(crate::steam::DEFAULT_PROTON_TOOL);
        std::fs::create_dir_all(&fake_proton).unwrap();
        std::fs::write(fake_proton.join("proton"), b"#!/bin/sh\n").unwrap();
        params.offline_str = Some(str_zip);
        params.offline_al = Some(al_zip);
        run_and_wait(params).await.expect("pipeline should succeed");

        let plugins_txt = root
            .join("steamapps/compatdata/489830/pfx/drive_c/users/steamuser")
            .join("AppData/Local/Skyrim Special Edition/Plugins.txt");
        let text = std::fs::read_to_string(&plugins_txt).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], "# This file is used by Skyrim to keep track of your downloaded content.");
        assert_eq!(lines[2], "*Skyrim.esm");
        assert_eq!(lines[7], "*_ResourcePack.esl");
        assert_eq!(lines[8], "*SkyrimTogether.esp");
        assert_eq!(lines[9], "*SkyrimTogetherQuestPatches.esp");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    #[tokio::test]
    async fn repairs_primary_even_when_legacy_profile_exists() {
        let root = std::env::temp_dir().join(format!("str-profile-repair-{}", std::process::id()));
        let params = test_params(&root);
        let user = root.join("steamapps/compatdata/489830/pfx/drive_c/users/steamuser");
        let legacy = user.join("Documents/My Games/Skyrim Special Edition");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("plugins.txt"), "SkyrimTogether.esp\n").unwrap();
        let data = params.game_dir.join("Data");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("SkyrimTogether.esp"), b"esp").unwrap();
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        let rep = Reporter::new(tx);
        enable_plugins(&params, &rep, &data).await.unwrap();
        let primary = plugins::primary_plugins_txt_path(&params.game_dir).unwrap();
        assert!(primary.is_file());
        assert!(!legacy.join("Plugins.txt").exists());
        assert!(std::fs::read_to_string(legacy.join("plugins.txt")).unwrap().contains("*SkyrimTogether.esp"));
        // Wine may have created the primary file with lowercase spelling.
        let lower = primary.with_file_name("plugins.txt");
        std::fs::rename(&primary, &lower).unwrap();
        enable_plugins(&params, &rep, &data).await.unwrap();
        assert!(!primary.exists());
        assert!(plugins::validate_plugins_text(
            &std::fs::read_to_string(lower).unwrap(),
            &["SkyrimTogether.esp".into()],
            false,
        ).is_ok());
        rx.close();
        std::fs::remove_dir_all(root).unwrap();
    }

    /// Drive a pipeline run to completion, returning the final summary.
    async fn run_and_wait(params: Params) -> Result<InstallSummary, String> {
        let (tx, mut rx) = tokio::sync::mpsc::channel(1024);
        tokio::spawn(run(params, tx));
        while let Some(event) = rx.recv().await {
            if let Event::Done(result) = event {
                return result;
            }
        }
        panic!("no Done event");
    }
}
