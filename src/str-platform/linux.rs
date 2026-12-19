//! Linux specifics: Steam roots (native + Flatpak), desktop entries, Steam
//! process management and detached launching.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::platform::PlatformResult;

/// Candidate Steam client roots (native installs + Flatpak).
pub fn steam_roots() -> Vec<PathBuf> {
    let home = match std::env::var("HOME") {
        Ok(h) => PathBuf::from(h),
        Err(_) => return Vec::new(),
    };
    let mut candidates = vec![
        home.join(".local/share/Steam"),
        home.join(".steam/root"),
        home.join(".steam/debian-installation"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        home.join(".var/app/com.valvesoftware.Steam/data/Steam"),
    ];
    if let Ok(root) = std::env::var("STEAM_ROOT") {
        candidates.insert(0, PathBuf::from(root));
    }
    let mut roots = Vec::new();
    for c in candidates {
        if let Ok(real) = std::fs::canonicalize(&c) {
            if real.join("steamapps").is_dir() && !roots.contains(&real) {
                roots.push(real);
            }
        }
    }
    roots
}

pub fn is_steam_running() -> bool {
    // Read /proc directly: no pgrep dependency needed. Flatpak Steam shows up
    // the same way (its client process is still named "steam").
    if let Ok(entries) = std::fs::read_dir("/proc") {
        for entry in entries.flatten() {
            if let Ok(comm) = std::fs::read_to_string(entry.path().join("comm")) {
                if comm.trim() == "steam" {
                    return true;
                }
            }
        }
    }
    false
}

pub fn flatpak_root(root: &Path) -> bool {
    root.components()
        .any(|part| part.as_os_str() == "com.valvesoftware.Steam")
}

/// Use the owner of the selected library, even if both clients are installed.
pub fn steam_command(root: Option<&Path>) -> Command {
    let default = root
        .is_none()
        .then(|| steam_roots().into_iter().next())
        .flatten();
    let root = root.or(default.as_deref());
    if root.is_some_and(flatpak_root) {
        let mut command = Command::new("flatpak");
        command.args(["run", "com.valvesoftware.Steam"]);
        command
    } else {
        Command::new(
            root.map(|r| r.join("steam"))
                .filter(|p| p.is_file())
                .unwrap_or_else(|| "steam".into()),
        )
    }
}

pub fn shutdown_steam(root: Option<&Path>) {
    let _ = steam_command(root).arg("-shutdown").spawn();
}

pub fn launch_steam(root: Option<&Path>) {
    let _ = steam_command(root).spawn();
}

pub fn launcher_replaced(dir: &Path) -> bool {
    let launcher = dir.join("SkyrimSELauncher.exe");
    launcher.is_symlink()
        && launcher.canonicalize().is_ok_and(|target| {
            dir.join("SkyrimTogether.exe")
                .canonicalize()
                .is_ok_and(|exe| target == exe)
        })
}

pub fn desktop_entry_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("XDG_DATA_HOME") {
        if !dir.is_empty() {
            return PathBuf::from(dir).join("applications");
        }
    }
    let home = std::env::var("HOME").unwrap_or_default();
    PathBuf::from(home).join(".local/share/applications")
}

pub fn desktop_dirs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        out.push(PathBuf::from(&home).join("Desktop"));
    }
    out.into_iter().filter(|p| p.is_dir()).collect()
}

/// Write an XDG desktop entry.
pub fn write_desktop_entry(
    path: &Path,
    name: &str,
    comment: &str,
    exec: &str,
    icon: &str,
    terminal: bool,
) -> PlatformResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let content = format!(
        "[Desktop Entry]\nType=Application\nName={name}\nComment={comment}\nExec={exec}\n\
         Icon={icon}\nTerminal={}\nCategories=Game;\nStartupNotify=false\n",
        if terminal { "true" } else { "false" }
    );
    std::fs::write(path, content).map_err(|e| format!("write {}: {e}", path.display()))?;
    let _ = Command::new("update-desktop-database")
        .arg(desktop_entry_dir())
        .output();
    Ok(())
}

const STR_KEY: &str = r"[Software\\TiltedPhoques\\TiltedEvolution\\Skyrim Special Edition]";

fn registry_values(dir: &Path) -> [String; 2] {
    let path = format!(
        "Z:{}",
        dir.to_string_lossy()
            .replace('/', "\\\\")
            .replace('"', "\\\"")
    );
    [
        format!("\"TitleExe\"=\"{path}\\\\SkyrimSE.exe\""),
        format!("\"TitlePath\"=\"{path}\""),
    ]
}

fn matches_registration(text: &str, dir: &Path) -> bool {
    let values = registry_values(dir);
    let mut section = false;
    let mut matched = [false; 2];
    for line in text.lines() {
        if line.starts_with('[') {
            section = line.starts_with(STR_KEY);
        }
        if section {
            for (i, value) in values.iter().enumerate() {
                if line.starts_with(value.split_once('=').unwrap().0) {
                    matched[i] = line == value;
                }
            }
        }
    }
    matched == [true, true]
}

pub fn registry_matches(user_reg: &Path, dir: &Path) -> bool {
    std::fs::read_to_string(user_reg).is_ok_and(|text| matches_registration(&text, dir))
}

pub fn register_game(user_reg: &Path, dir: &Path) -> PlatformResult<bool> {
    let text = std::fs::read_to_string(user_reg)
        .map_err(|e| format!("read {}: {e}", user_reg.display()))?;
    if matches_registration(&text, dir) {
        return Ok(false);
    }
    let mut out = String::new();
    let mut section = false;
    for line in text.lines() {
        if line.starts_with('[') {
            section = line.starts_with(STR_KEY);
        }
        if section && (line.starts_with("\"TitleExe\"=") || line.starts_with("\"TitlePath\"=")) {
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    let values = registry_values(dir);
    out.push_str(&format!(
        "\n{STR_KEY} {}\n{}\n{}\n",
        crate::paths::unix_now(),
        values[0],
        values[1]
    ));
    crate::paths::atomic_write(user_reg, out.as_bytes())?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checks_both_values_in_right_section_and_repairs_stale_paths() {
        let root = tempfile::tempdir().unwrap();
        let reg = root.path().join("user.reg");
        let old = Path::new("/old");
        let new = Path::new("/new");
        std::fs::write(
            &reg,
            format!("[Other]\n{}\n", registry_values(new).join("\n")),
        )
        .unwrap();
        assert!(!registry_matches(&reg, new));
        assert!(register_game(&reg, old).unwrap());
        assert!(register_game(&reg, new).unwrap());
        assert!(!register_game(&reg, new).unwrap());
        assert!(registry_matches(&reg, new));
        assert!(!registry_matches(&reg, old));
    }

    #[test]
    fn chooses_matching_steam_client() {
        let root = Path::new("/home/deck/.var/app/com.valvesoftware.Steam/data/Steam");
        assert_eq!(steam_command(Some(root)).get_program(), "flatpak");
        assert_eq!(
            steam_command(Some(Path::new("/nonexistent"))).get_program(),
            "steam"
        );
    }
}
