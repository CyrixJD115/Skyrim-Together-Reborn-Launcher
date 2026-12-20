//! Launching Skyrim Together, vanilla Skyrim and the dedicated server.

use std::path::{Path, PathBuf};

use crate::steam::SKYRIM_APPID;

/// Everything needed to build launchers.
#[derive(Clone)]
#[cfg_attr(target_os = "windows", allow(dead_code))]
pub struct LaunchContext {
    pub game_dir: PathBuf,
    pub steam_root: Option<PathBuf>,
    pub proton_tool: String,
    pub dirs: crate::paths::AppDirs,
}

#[cfg(target_os = "windows")]
pub fn launch_together(ctx: &LaunchContext) -> Result<(), String> {
    crate::checks::validate_launch(&ctx.game_dir)?;
    let exe = ctx.game_dir.join("SkyrimTogether.exe");
    crate::platform::native::write_str_registry(&ctx.game_dir)?;
    if !crate::platform::windows::is_gog(&ctx.game_dir) {
        crate::platform::native::ensure_steam_running();
    }
    crate::platform::native::spawn_detached(&exe, &[], &ctx.game_dir)
}

#[cfg(target_os = "windows")]
pub fn launch_vanilla(ctx: &LaunchContext) -> Result<(), String> {
    if crate::platform::windows::is_gog(&ctx.game_dir) {
        return crate::platform::native::spawn_detached(
            &ctx.game_dir.join("SkyrimSELauncher.exe"),
            &[],
            &ctx.game_dir,
        );
    }
    // Launch through Steam; this bypasses the STR launcher replacement and any
    // manual launching, using the official launcher path.
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("cmd")
        .args([
            "/C",
            "start",
            "",
            &format!("steam://rungameid/{SKYRIM_APPID}"),
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("failed to open Steam: {e}"))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn launch_together(ctx: &LaunchContext) -> Result<(), String> {
    crate::checks::validate_launch(&ctx.game_dir)?;
    let root = resolve_steam_root(ctx.steam_root.as_deref());
    // When Steam owns the configured replacement, let it set up the runtime,
    // sandbox and controller mapping (including Flatpak and Game Mode).
    if crate::platform::linux::launcher_replaced(&ctx.game_dir)
        && crate::proton::current_compat_tool(&root, SKYRIM_APPID).as_deref()
            == Some(&ctx.proton_tool)
        && resolve_proton_path(&root, &ctx.proton_tool).is_file()
    {
        crate::display::prepare(&ctx.game_dir)?;
        return start_steam_game(ctx);
    }
    let script = ensure_launch_script(ctx)?;
    crate::display::prepare(&ctx.game_dir)?;
    run_script(
        &script,
        &ctx.dirs.logs.join("launch.log"),
        &ctx.game_dir,
        &[],
    )
}

#[cfg(all(unix, not(target_os = "macos")))]
fn start_steam_game(ctx: &LaunchContext) -> Result<(), String> {
    crate::platform::linux::steam_command(ctx.steam_root.as_deref())
        .args(["-applaunch", SKYRIM_APPID])
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Failed to start Steam: {e}"))
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn launch_vanilla(ctx: &LaunchContext) -> Result<(), String> {
    if crate::platform::linux::launcher_replaced(&ctx.game_dir) {
        let script = ensure_launch_script(ctx)?;
        run_script(
            &script,
            &ctx.dirs.logs.join("launch.log"),
            &ctx.game_dir,
            &["--base-game"],
        )
    } else {
        start_steam_game(ctx)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn run_script(script: &Path, log: &Path, cwd: &Path, args: &[&str]) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(log)
        .map_err(|e| format!("Open {}: {e}", log.display()))?;
    std::process::Command::new("bash")
        .arg(script)
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stderr(out.try_clone().map_err(|e| e.to_string())?)
        .stdout(out)
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Start {}: {e}", script.display()))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn quote(path: &Path) -> String {
    format!("'{}'", path.to_string_lossy().replace('\'', "'\\''"))
}

/// (Re)generate the Linux launch script. Cheap and idempotent.
#[cfg(all(unix, not(target_os = "macos")))]
pub fn ensure_launch_script(ctx: &LaunchContext) -> Result<PathBuf, String> {
    use crate::steam::SKYRIM_APPID;
    let script_path = ctx.dirs.scripts.join("launch-skyrim-together.sh");
    let steam_root = resolve_steam_root(ctx.steam_root.as_deref());
    let compat = crate::steam::compat_dir_for(&ctx.game_dir)
        .unwrap_or_else(|| steam_root.join("steamapps/compatdata").join(SKYRIM_APPID));
    let proton_path = resolve_proton_path(&steam_root, &ctx.proton_tool);
    if !proton_path.is_file() {
        return Err(format!(
            "The compatibility tool \"{}\" is not installed ({})\nPress Install first — it \
             downloads and selects the right GE-Proton automatically.",
            ctx.proton_tool,
            proton_path.display()
        ));
    }
    let script = format!(
        r#"#!/usr/bin/env bash
# Generated by STR Launcher {version} — launches Skyrim Together Reborn with
# the game's own Proton prefix.

GAME_DIR={game_dir}
PROTON={proton_path}
COMPAT_DATA={compat}
STEAM_ROOT={steam_root}
GAME_EXE=SkyrimTogether.exe
if [[ "$1" == "--base-game" ]]; then
    GAME_EXE=SkyrimSE.exe
    shift
fi

export STEAM_COMPAT_CLIENT_INSTALL_PATH="$STEAM_ROOT"
export STEAM_COMPAT_DATA_PATH="$COMPAT_DATA"
export STEAM_COMPAT_TOOL_PATHS="${{PROTON%/proton}}"
export STEAM_COMPAT_APP_ID="{appid}"
export SteamAppId="{appid}"
export SteamGameId="{appid}"
export PROTON_VERB="run"

if ! pgrep -x steam >/dev/null 2>&1; then
    echo "Starting Steam..."
    ({steam_command} -silent >/dev/null 2>&1 &)
    for _ in $(seq 1 30); do
        pgrep -x steam >/dev/null 2>&1 && break
        sleep 1
    done
    if ! pgrep -x steam >/dev/null 2>&1; then
        echo "Steam did not start. Open Steam and retry." >&2
        exit 1
    fi
fi

if [ ! -f "$PROTON" ]; then
    echo "[$(date '+%F %T')] ERROR: Proton not found at $PROTON" >&2
    exit 1
fi
if [ ! -f "$GAME_DIR/$GAME_EXE" ]; then
    echo "[$(date '+%F %T')] ERROR: $GAME_EXE missing in $GAME_DIR" >&2
    exit 1
fi

cd "$GAME_DIR" || exit 1
echo "[$(date '+%F %T')] launching $GAME_EXE with $(basename "$PROTON"), prefix $COMPAT_DATA"
exec "$PROTON" run "$GAME_DIR/$GAME_EXE" "$@"
"#,
        version = crate::paths::APP_VERSION,
        game_dir = quote(&ctx.game_dir),
        steam_command = if crate::platform::linux::flatpak_root(&steam_root) {
            "flatpak run com.valvesoftware.Steam"
        } else if steam_root.join("steam").is_file() {
            r#""$STEAM_ROOT/steam""#
        } else {
            "steam"
        },
        proton_path = quote(&proton_path),
        compat = quote(&compat),
        steam_root = quote(&steam_root),
        appid = SKYRIM_APPID,
    );
    std::fs::create_dir_all(&ctx.dirs.scripts).map_err(|e| e.to_string())?;
    std::fs::write(&script_path, script)
        .map_err(|e| format!("write {}: {e}", script_path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    Ok(script_path)
}

// ---------------------------------------------------------------------------
// Dedicated server
// ---------------------------------------------------------------------------

pub fn server_dir(dirs: &crate::paths::AppDirs) -> PathBuf {
    dirs.data.join("server")
}

#[cfg(target_os = "windows")]
pub fn launch_server(dirs: &crate::paths::AppDirs) -> Result<(), String> {
    let dir = server_dir(dirs);
    let exe = find_server_exe(&dir).ok_or_else(|| {
        "The server is not installed yet — use \"Get server\" in the Server section.".to_string()
    })?;
    crate::platform::native::spawn_detached(&exe, &[], exe.parent().unwrap_or(&dir))
}

/// The Steam root to drive: the detected one, else the first known root,
/// else the default install location.
#[cfg(all(unix, not(target_os = "macos")))]
fn resolve_steam_root(explicit: Option<&Path>) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .or_else(|| crate::steam::steam_roots().into_iter().next())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share/Steam")
        })
}

/// The `proton` script of the named compatibility tool, or where Install
/// would have put it (checked for existence by the callers).
#[cfg(all(unix, not(target_os = "macos")))]
fn resolve_proton_path(steam_root: &Path, tool: &str) -> PathBuf {
    let roots = [steam_root.to_path_buf()];
    crate::proton::find_tool(&roots, tool)
        .map(|t| t.path.join("proton"))
        .unwrap_or_else(|| {
            steam_root
                .join("compatibilitytools.d")
                .join(tool)
                .join("proton")
        })
}

#[cfg(all(unix, not(target_os = "macos")))]
pub fn launch_server(ctx: &LaunchContext, dirs: &crate::paths::AppDirs) -> Result<(), String> {
    let dir = server_dir(dirs);
    let exe = find_server_exe(&dir).ok_or_else(|| {
        "The server is not installed yet — use \"Get server\" in the Server section.".to_string()
    })?;
    let compat = dirs.data.join("server-compat");
    std::fs::create_dir_all(&compat).map_err(|e| e.to_string())?;
    let steam_root = resolve_steam_root(ctx.steam_root.as_deref());
    let proton_path = resolve_proton_path(&steam_root, &ctx.proton_tool);
    if !proton_path.is_file() {
        return Err(format!(
            "Install {} before starting the server.",
            ctx.proton_tool
        ));
    }
    let script_path = dirs.scripts.join("launch-skyrim-server.sh");
    let script = format!(
        r#"#!/usr/bin/env bash
# Generated by STR Launcher — runs the dedicated Skyrim Together server under Proton.
PROTON={proton_path}
export STEAM_COMPAT_CLIENT_INSTALL_PATH={steam_root}
export STEAM_COMPAT_DATA_PATH={compat}
export STEAM_COMPAT_TOOL_PATHS="${{PROTON%/proton}}"
export STEAM_COMPAT_APP_ID="{appid}"
export SteamAppId="{appid}"
export PROTON_VERB="run"
cd {dir} || exit 1
exec "$PROTON" run {exe}
"#,
        steam_root = quote(&steam_root),
        compat = quote(&compat),
        appid = SKYRIM_APPID,
        proton_path = quote(&proton_path),
        dir = quote(exe.parent().unwrap_or(&dir)),
        exe = quote(&exe),
    );
    std::fs::write(&script_path, &script).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&script_path, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| e.to_string())?;
    }
    run_script(&script_path, &dirs.logs.join("server.log"), &dir, &[])
}

pub fn find_server_exe(dir: &Path) -> Option<PathBuf> {
    fn walk(d: &Path, depth: usize) -> Option<PathBuf> {
        if depth > 3 {
            return None;
        }
        if let Ok(entries) = std::fs::read_dir(d) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_file() {
                    let name = p
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase();
                    if name == "skyrimtogetherserver.exe" || name == "stserver.exe" {
                        return Some(p);
                    }
                } else if p.is_dir() {
                    if let Some(found) = walk(&p, depth + 1) {
                        return Some(found);
                    }
                }
            }
        }
        None
    }
    walk(dir, 0)
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    #[test]
    fn generated_script_keeps_literal_paths_and_uses_the_game_prefix() {
        let root = tempfile::tempdir().unwrap();
        let steam = root.path().join("com.valvesoftware.Steam/Steam");
        let game = root
            .path()
            .join("User's $games/steamapps/common/Skyrim Special Edition");
        let tool = crate::proton::default_tool_name();
        let proton = steam.join("compatibilitytools.d").join(&tool);
        std::fs::create_dir_all(&proton).unwrap();
        std::fs::create_dir_all(&game).unwrap();
        std::fs::write(game.join("SkyrimTogether.exe"), b"dummy").unwrap();
        std::fs::write(game.join("SkyrimSE.exe"), b"dummy").unwrap();
        let ctx = LaunchContext {
            game_dir: game.clone(),
            steam_root: Some(steam),
            proton_tool: tool,
            dirs: crate::paths::AppDirs {
                config: root.path().into(),
                data: root.path().into(),
                downloads: root.path().into(),
                staging: root.path().into(),
                cc_backup: root.path().into(),
                scripts: root.path().into(),
                logs: root.path().into(),
            },
        };
        let script = ensure_fake_tool(&proton, &ctx);
        let text = std::fs::read_to_string(&script).unwrap();
        assert!(text.contains("flatpak run com.valvesoftware.Steam"));
        for (argument, exe) in [("", "SkyrimTogether.exe"), ("--base-game", "SkyrimSE.exe")] {
            let output = std::process::Command::new("bash")
                .arg(&script)
                .arg(argument)
                .env("PATH", format!("{}:/usr/bin:/bin", proton.display()))
                .output()
                .unwrap();
            assert!(output.status.success());
            let result = String::from_utf8(output.stdout).unwrap();
            let expected = format!(
                "{}\n{}\n",
                crate::steam::compat_dir_for(&game).unwrap().display(),
                game.join(exe).display()
            );
            assert!(result.ends_with(&expected), "{result}");
        }
    }

    fn ensure_fake_tool(proton: &Path, ctx: &LaunchContext) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        for (name, body) in [
            ("pgrep", "exit 0"),
            (
                "proton",
                r#"echo "$STEAM_COMPAT_DATA_PATH"
echo "$2""#,
            ),
        ] {
            let path = proton.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        ensure_launch_script(ctx).unwrap()
    }
}
