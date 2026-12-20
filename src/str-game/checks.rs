//! Read-only probes shared by the Client tab, launch and headless diagnostics.
use std::path::Path;

use crate::{
    config::{InstallManifest, LaunchMode},
    manifest, plugins, runtime,
};

#[derive(Debug, Clone, serde::Serialize)]
pub struct Check {
    pub ok: bool,
    pub label: &'static str,
    pub detail: String,
}

impl Check {
    fn new(ok: bool, label: &'static str, detail: impl Into<String>) -> Self {
        Self {
            ok,
            label,
            detail: detail.into(),
        }
    }

    fn result(label: &'static str, result: Result<String, String>) -> Self {
        match result {
            Ok(detail) => Self::new(true, label, detail),
            Err(detail) => Self::new(false, label, detail),
        }
    }
}

#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct Input<'a> {
    pub game_dir: Option<&'a Path>,
    pub game_version: Option<&'a str>,
    pub str_version: Option<&'a str>,
    pub steam_root: Option<&'a Path>,
    pub proton_tool: &'a str,
    pub launch_mode: LaunchMode,
}

pub fn base_files(dir: &Path) -> Result<String, String> {
    if dir.join(".egstore").is_dir() || dir.join("MicrosoftGame.config").is_file() {
        return Err("Epic and Game Pass editions are unsupported. Select the Steam or Windows GOG game folder.".into());
    }
    let data = dir.join("Data");
    let missing: Vec<_> = plugins::BASE_PLUGINS
        .into_iter()
        .chain(["_ResourcePack.bsa"])
        .filter(|name| !plugins::existing_child(&data, name).is_file())
        .collect();
    if missing.is_empty() {
        Ok("All five masters and both ResourcePack files found.".into())
    } else {
        Err(format!(
            "Missing {}. Verify Skyrim’s game files before installing.",
            missing.join(", ")
        ))
    }
}

pub fn first_run(dir: &Path) -> Result<String, String> {
    #[cfg(all(unix, not(target_os = "macos")))]
    if !crate::steam::compat_dir_for(dir).is_some_and(|p| p.join("pfx/user.reg").is_file()) {
        return Err("Missing Skyrim Proton prefix (489830). Launch Skyrim once through Steam, reach the menu and quit.".into());
    }
    let prefs = plugins::preferences_path(dir)
        .filter(|p| crate::paths::file_size(p) > 0)
        .ok_or(
            "Missing SkyrimPrefs.ini. Launch the base game once, reach the main menu and quit.",
        )?;
    Ok(prefs.display().to_string())
}

/// Required client components in both 1.8.4 packages. A missing browser
/// process or web bundle can leave the overlay blank and capture input.
pub fn client_resources(dir: &Path) -> Result<(), String> {
    let missing: Vec<_> = [
        "EarlyLoad.dll",
        "TPProcess.exe",
        "libcef.dll",
        "resources.pak",
        "UI/index.html",
        "UI/main.js",
        "Data/scripts/SkyrimTogetherVerifyLaunchScript.pex",
    ]
    .into_iter()
    .filter(|rel| crate::paths::file_size(&crate::plugins::resolve_file(dir, rel)) == 0)
    .collect();
    if !missing.is_empty() {
        return Err(format!(
            "Missing client resources ({}). Reinstall the complete STR ZIP.",
            missing.join(", ")
        ));
    }
    Ok(())
}

fn client(dir: &Path, runtime: &manifest::GameVersionRow) -> Result<String, String> {
    let exe = dir.join("SkyrimTogether.exe");
    if !exe.is_file() {
        return Err(format!("Install {}.", runtime.client.instructions()));
    }
    let target = runtime::client_target(&exe);
    runtime.validate_client(target)?;
    let data = dir.join("Data");
    let missing: Vec<_> = plugins::STR_PLUGINS
        .iter()
        .filter(|plugin| !plugins::existing_child(&data, plugin).is_file())
        .copied()
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "Missing {}. Reinstall from the complete Skyrim Together ZIP.",
            missing.join(", ")
        ));
    }
    client_resources(dir)?;
    Ok(if target.is_some() {
        format!(
            "Client matches Skyrim {}. Both multiplayer plugins are present.",
            runtime.runtime
        )
    } else {
        "Executable and plugins found. Client build could not be identified.".into()
    })
}

/// Block known launch failures. Recommendations (e.g. a vanilla mod list)
/// and Steam shortcut issues should not block direct launches.
pub fn validate_launch(dir: &Path) -> Result<(), String> {
    let game = runtime::detect(dir)?;
    first_run(dir)?;
    base_files(dir)?;
    client(dir, game)?;
    game.address_library(&dir.join("Data"))?;
    Ok(())
}

pub fn run(input: Input<'_>) -> Vec<Check> {
    let Some(dir) = input.game_dir else {
        return vec![Check::new(
            false,
            "Skyrim Special Edition",
            "Select the folder containing SkyrimSE.exe in Settings.",
        )];
    };
    let mut checks = vec![
        Check::new(
            dir.join("SkyrimSE.exe").is_file(),
            "Skyrim Special Edition",
            dir.display().to_string(),
        ),
        Check::result("Base game", base_files(dir)),
        Check::result("First launch", first_run(dir)),
    ];
    let game = input
        .game_version
        .ok_or_else(|| "SkyrimSE.exe version unreadable. Verify the game files.".to_string())
        .and_then(runtime::supported);
    match game {
        Ok(game) => {
            checks.push(Check::new(
                true,
                "Game build",
                format!("{} · {}", game.runtime, game.client.instructions()),
            ));
            checks.push(Check::result("Skyrim Together Reborn", client(dir, game)));
            checks.push(Check::result(
                "Address Library",
                game.address_library(&dir.join("Data"))
                    .map(|_| game.library_file()),
            ));
            if dir.join("SkyrimTogether.exe").is_file() {
                let installed = InstallManifest::load(dir);
                let versions = manifest::fingerprints(
                    manifest::embedded(),
                    game,
                    input.str_version,
                    installed.str_file_id,
                    installed.address_library_version.as_deref(),
                );
                if !versions.is_empty() {
                    let issues = manifest::issues(&versions, dir, true);
                    checks.push(Check::new(
                        issues.is_empty(),
                        "File integrity",
                        if issues.is_empty() {
                            format!(
                                "{} known files checked. Large archives checked by size.",
                                versions.iter().map(|v| v.files.len()).sum::<usize>()
                            )
                        } else {
                            format!(
                                "{}. Verify the game files or reinstall the affected mod.",
                                issues
                                    .iter()
                                    .map(ToString::to_string)
                                    .collect::<Vec<_>>()
                                    .join(", ")
                            )
                        },
                    ));
                }
            }
        }
        Err(message) => checks.push(Check::new(false, "Game build", message)),
    }
    checks.push(Check::result("Plugins.txt", check_plugins(dir)));
    let cc = crate::cc_clean::cc_present(dir);
    checks.push(Check::new(!cc,"Creation Club",if cc {
        "Bundled content present. Disable the Anniversary Upgrade DLC and enable cleanup before reinstalling."
    } else {"Bundled Creation Club files absent."}));
    checks.push(Check::result("Input", crate::input::status(dir)));
    #[cfg(all(unix, not(target_os = "macos")))]
    linux_checks(dir, &mut checks, &input);
    #[cfg(target_os = "windows")]
    {
        let registered = crate::platform::windows::registry_matches(dir);
        checks.push(Check::new(
            registered,
            "Windows registry",
            if registered {
                "TitleExe and TitlePath match this Skyrim installation."
            } else {
                "Launch Together will set the path to SkyrimSE.exe."
            },
        ));
    }
    checks
}

fn check_plugins(dir: &Path) -> Result<String, String> {
    let path = plugins::primary_plugins_txt_path(dir).ok_or("Cannot locate the active profile.")?;
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("{} ({e}). Install to create the list.", path.display()))?;
    plugins::validate_plugins_text(
        &text,
        &plugins::STR_PLUGINS.map(String::from),
        plugins::implicit_resource_pack(dir),
    )?;
    Ok(format!("Recommended order enabled in {}", path.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn linux_checks(dir: &Path, checks: &mut Vec<Check>, input: &Input<'_>) {
    use crate::steam::{self, SKYRIM_APPID};
    checks.push(Check::result("Proton display", crate::display::status(dir)));
    let root = input
        .steam_root
        .map(Path::to_path_buf)
        .or_else(|| steam::steam_roots().into_iter().next());
    let roots: Vec<_> = root.iter().cloned().collect();
    let tool = crate::proton::find_tool(&roots, input.proton_tool);
    let recommended = input.proton_tool.starts_with("GE-Proton10-");
    checks.push(Check::new(
        tool.is_some() && recommended,
        "Proton tool",
        match tool {
            Some(t) if recommended => format!("{} ({})", t.name, t.path.display()),
            Some(t) => format!(
                "{} selected. Use GE-Proton10-34 for STR 1.8. Wine 11 can close immediately.",
                t.name
            ),
            None => format!(
                "{} missing from this Steam installation. Install GE-Proton10-34.",
                input.proton_tool
            ),
        },
    ));
    let registered = steam::compat_dir_for(dir)
        .is_some_and(|p| crate::platform::linux::registry_matches(&p.join("pfx/user.reg"), dir));
    checks.push(Check::new(
        registered,
        "Proton registry",
        if registered {
            "TitleExe and TitlePath point to this game."
        } else {
            "Install to register this game in the 489830 prefix."
        },
    ));
    match input.launch_mode {
        LaunchMode::LauncherReplacement => {
            let active = root
                .as_deref()
                .and_then(|r| crate::proton::current_compat_tool(r, SKYRIM_APPID));
            checks.push(Check::new(active.as_deref()==Some(input.proton_tool),"Steam compatibility",
                if active.as_deref()==Some(input.proton_tool) {
                    format!("Steam uses {} for Skyrim.",input.proton_tool)
                } else {
                    format!("Steam uses {}. Set {} in Properties → Compatibility or apply the pending restart.",active.as_deref().unwrap_or("its default"),input.proton_tool)
                }));
            let linked = crate::platform::linux::launcher_replaced(dir);
            checks.push(Check::new(
                linked,
                "Steam launch",
                if linked {
                    "SkyrimSELauncher.exe points to SkyrimTogether.exe."
                } else {
                    "Reinstall to link SkyrimSELauncher.exe to SkyrimTogether.exe."
                },
            ));
        }
        LaunchMode::SteamGame => {
            let found = crate::steam_entry::find_entry(root.as_deref()).is_some();
            checks.push(Check::new(
                found,
                "Steam shortcut",
                if found {
                    "Skyrim Together Reborn is in Steam."
                } else {
                    "Install to add the multiplayer shortcut."
                },
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skyrim_ccc_can_supply_only_the_installed_resource_pack() {
        use std::fs;
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("steamapps/common/Skyrim Special Edition");
        fs::create_dir_all(dir.join("Data")).unwrap();
        let list = plugins::primary_plugins_txt_path(&dir).unwrap();
        fs::create_dir_all(list.parent().unwrap()).unwrap();
        let together = "*SkyrimTogether.esp\r\n*SkyrimTogetherQuestPatches.esp\r\n";
        fs::write(&list, together).unwrap();
        let catalog = dir.join("skyrim.CCC");
        fs::write(&catalog, "\u{feff}_resourcepack.ESL\r\nOther.esl\r\n").unwrap();
        assert!(check_plugins(&dir).is_err());
        fs::write(dir.join("Data/_ResourcePack.esl"), b"pack").unwrap();
        assert!(check_plugins(&dir).is_ok());
        assert_eq!(fs::read_to_string(&list).unwrap(), together);
        fs::write(&list, format!("*_ResourcePack.esl\n{together}")).unwrap();
        assert!(check_plugins(&dir).is_ok());
        for invalid in [
            format!("{together}*Extra.esp\n"),
            "*SkyrimTogetherQuestPatches.esp\n*SkyrimTogether.esp".into(),
            "*SkyrimTogether.esp".into(),
        ] {
            fs::write(&list, invalid).unwrap();
            assert!(check_plugins(&dir).is_err());
        }
        fs::write(&list, together).unwrap();
        fs::write(&catalog, "#_ResourcePack.esl\n_ResourcePack.esl.bak\n").unwrap();
        assert!(check_plugins(&dir).is_err());
        fs::remove_file(&catalog).unwrap();
        assert!(check_plugins(&dir).is_err());
    }

    #[test]
    fn missing_plugins_cannot_pass_as_a_pluginless_release() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("steamapps/common/Skyrim Special Edition");
        std::fs::create_dir_all(dir.join("Data")).unwrap();
        std::fs::write(dir.join("SkyrimTogether.exe"), b"exe").unwrap();
        let game = runtime::supported("1.7.104").unwrap();
        assert!(client(&dir, game)
            .unwrap_err()
            .contains("SkyrimTogether.esp"));
        assert!(check_plugins(&dir).is_err());
        assert!(base_files(&dir).is_err());
        assert!(first_run(&dir).is_err());
    }
}
