//! Skyrim reads [Display] from its Proton prefix even when Steam bypasses
//! the Bethesda launcher. Both Steam integration modes share that profile.
use std::fs;
use std::path::{Path, PathBuf};

use crate::preferences::{self, prefs, Ini};

const FULL: &str = "bFull Screen";
const BORDERLESS: &str = "bBorderless";
const GROUP: &str = "Display";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Fullscreen,
    Borderless,
    Keep,
}

impl Mode {
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "fullscreen" => Ok(Self::Fullscreen),
            "borderless" => Ok(Self::Borderless),
            "keep" => Ok(Self::Keep),
            _ => Err("Choose fullscreen, borderless or keep.".into()),
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Fullscreen => "fullscreen",
            Self::Borderless => "borderless",
            Self::Keep => "keep",
        }
    }

    fn flags(self) -> Option<[(&'static str, bool); 2]> {
        match self {
            Self::Fullscreen => Some([(FULL, true), (BORDERLESS, false)]),
            Self::Borderless => Some([(FULL, false), (BORDERLESS, true)]),
            Self::Keep => None,
        }
    }
}

fn mode_path(game: &Path) -> Result<PathBuf, String> {
    crate::steam::compat_dir_for(game)
        .filter(|dir| dir.join("pfx").is_dir())
        .map(|dir| dir.join("str-launcher-display"))
        .ok_or_else(|| "Missing Skyrim Proton prefix. Run Skyrim once through Steam.".into())
}

fn selected(game: &Path) -> Result<Mode, String> {
    let path = mode_path(game)?;
    match fs::read_to_string(&path) {
        Ok(value) => Mode::parse(value.trim()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Mode::Fullscreen),
        Err(e) => Err(format!("Read {}: {e}", path.display())),
    }
}

fn backup(path: &Path) -> PathBuf {
    preferences::backup_path(path, ".str-launcher-display-backup")
}

pub fn has_backup(game: &Path) -> bool {
    prefs(game).is_ok_and(|p| backup(&p).is_file())
}

pub fn status(game: &Path) -> Result<String, String> {
    let mode = selected(game)?;
    if mode == Mode::Keep {
        return Ok("Using Skyrim’s own display settings. Automatic changes are off.".into());
    }
    let path = prefs(game)?;
    let ini = Ini::load(&path)?;
    let current = match (ini.flag(GROUP, FULL)?, ini.flag(GROUP, BORDERLESS)?) {
        (Some(true), Some(false)) => "fullscreen",
        (Some(false), Some(true)) => "borderless",
        (Some(false), Some(false)) => "windowed",
        _ => "unspecified or conflicting",
    };
    if mode.name() == current {
        Ok(format!(
            "Skyrim is set to {current}. Launch Together keeps this mode."
        ))
    } else {
        if path
            .metadata()
            .map_err(|e| e.to_string())?
            .permissions()
            .readonly()
        {
            return Err(
                "SkyrimPrefs.ini is read-only. Allow writes or select Keep Current.".into(),
            );
        }
        Ok(format!("Skyrim is {current}. Launch Together will apply {}. For Steam shortcuts, select the mode here first.", mode.name()))
    }
}

fn apply(game: &Path, mode: Mode) -> Result<bool, String> {
    let Some(flags) = mode.flags() else {
        return Ok(false);
    };
    let path = prefs(game)?;
    preferences::update(&path, &backup(&path), GROUP, &flags)
}

/// Apply after install for Steam and desktop shortcuts, and again before either
/// launcher route in case Skyrim or a graphics reset changed the INI.
pub fn prepare(game: &Path) -> Result<bool, String> {
    let mode = selected(game)?;
    apply(game, mode).map_err(|e| {
        format!("Proton display: {e} Select Keep Current to leave Skyrim’s display settings alone.")
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Select(Mode),
    Restore,
}

impl Action {
    pub fn run(self, game: &Path) -> Result<String, String> {
        match self {
            Self::Select(mode) => select(game, mode),
            Self::Restore => restore(game),
        }
    }
}

fn select(game: &Path, mode: Mode) -> Result<String, String> {
    let path = mode_path(game)?;
    apply(game, mode)?;
    crate::paths::atomic_write(&path, mode.name().as_bytes())?;
    status(game)
}

fn restore(game: &Path) -> Result<String, String> {
    let path = prefs(game)?;
    preferences::restore(&path, &backup(&path), GROUP, &[FULL, BORDERLESS])?;
    select(game, Mode::Keep)?;
    Ok("Previous display settings restored. Automatic changes are off.".into())
}

/// Uninstall should leave subsequent edits made by the player alone.
pub fn undo(game: &Path) -> Result<(), String> {
    if !has_backup(game) {
        return Ok(());
    }
    let Some(flags) = selected(game)?.flags() else {
        return Ok(());
    };
    let path = prefs(game)?;
    let ini = Ini::load(&path)?;
    for (key, on) in flags {
        if ini.flag(GROUP, key)? != Some(on) {
            return Ok(());
        }
    }
    preferences::restore(&path, &backup(&path), GROUP, &[FULL, BORDERLESS])
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOWED: &[u8] = b"\xef\xbb\xbf[Display]\r\nbBorderless=0\r\nbFull Screen=0\r\niSize H=1080\r\niSize W=1920\r\n[MAIN]\r\nbGamepadEnable=1\r\n";

    fn profile(bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let tmp = tempfile::tempdir().unwrap();
        let game = tmp
            .path()
            .join("Steam Library/steamapps/common/Skyrim Special Edition");
        let dir = crate::steam::compat_dir_for(&game)
            .unwrap()
            .join("pfx/drive_c/users/steamuser/My Documents/My Games/Skyrim Special Edition");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("skyrimprefs.INI");
        fs::write(&path, bytes).unwrap();
        (tmp, game, path)
    }

    #[test]
    fn windowed_profile_becomes_fullscreen_and_survives_a_reset() {
        let (_tmp, game, path) = profile(WINDOWED);
        assert!(status(&game).unwrap().contains("windowed"));
        assert_eq!(fs::read(&path).unwrap(), WINDOWED);
        assert!(!has_backup(&game));
        assert!(prepare(&game).unwrap());
        let expected = std::str::from_utf8(WINDOWED)
            .unwrap()
            .replace("bFull Screen=0", "bFull Screen=1");
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);
        assert!(!prepare(&game).unwrap());
        fs::write(
            &path,
            expected
                .replace("bFull Screen=1", "bFull Screen=0")
                .replace("1920", "2560"),
        )
        .unwrap();
        assert!(prepare(&game).unwrap());
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            expected.replace("1920", "2560")
        );
        assert_eq!(fs::read(backup(&path)).unwrap(), WINDOWED);
        undo(&game).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            std::str::from_utf8(WINDOWED)
                .unwrap()
                .replace("1920", "2560")
        );
    }

    #[test]
    fn explicit_modes_are_per_prefix_and_independent_of_input_restore() {
        use crate::input;
        let (_one, game, path) = profile(WINDOWED);
        let (_two, other, _) = profile(WINDOWED);
        input::apply(&game, input::Action::Keyboard).unwrap();
        select(&game, Mode::Borderless).unwrap();
        assert_eq!(selected(&game).unwrap(), Mode::Borderless);
        assert_eq!(selected(&other).unwrap(), Mode::Fullscreen);
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("bBorderless=1\r\nbFull Screen=0"));
        input::apply(&game, input::Action::Restore).unwrap();
        assert!(fs::read_to_string(&path).unwrap().contains("bBorderless=1"));
        restore(&game).unwrap();
        assert_eq!(fs::read(&path).unwrap(), WINDOWED);
        assert!(!prepare(&game).unwrap());
        assert_eq!(selected(&game).unwrap(), Mode::Keep);
        select(&game, Mode::Fullscreen).unwrap();
        input::apply(&game, input::Action::Keyboard).unwrap();
        restore(&game).unwrap();
        assert!(fs::read_to_string(&path)
            .unwrap()
            .contains("bGamepadEnable=0"));
    }

    #[test]
    fn missing_flags_utf16_and_mixed_case_are_lossless() {
        for text in [
            "[MAIN]\r\nbGamepadEnable=1",
            "[Display]",
            "[display]\r\nbBorderless=1\r\n",
            "[Other]\r\nbFull Screen=0\r\n[DISPLAY]\r\n bFULL Screen = 0 ; comment\r\nbBorderless=1\r\n; 日本語",
        ] {
            let bytes: Vec<_> = format!("\u{feff}{text}").encode_utf16().flat_map(u16::to_le_bytes).collect();
            let (_dir, game, path) = profile(&bytes);
            assert!(prepare(&game).unwrap());
            assert!(status(&game).unwrap().contains("set to fullscreen"));
            restore(&game).unwrap();
            assert_eq!(fs::read(path).unwrap(),bytes);
        }
    }

    #[test]
    fn ambiguous_or_read_only_preferences_are_not_partially_rewritten() {
        use std::os::unix::fs::PermissionsExt;
        for bytes in [
            b"[Display]\nbFull Screen=0\nbBorderless=1\nbBorderless=0".as_slice(),
            b"[Display]\nbFull Screen=maybe",
            WINDOWED,
        ] {
            let (_tmp, game, path) = profile(bytes);
            if bytes == WINDOWED {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
            }
            assert!(prepare(&game).is_err());
            assert!(status(&game).is_err());
            assert_eq!(fs::read(&path).unwrap(), bytes);
            assert!(!has_backup(&game));
            select(&game, Mode::Keep).unwrap();
            assert!(!prepare(&game).unwrap());
        }
    }

    #[test]
    fn uninstall_respects_manual_changes_and_fullscreen_needs_no_backup() {
        let (_tmp, game, path) = profile(b"[Display]\nbFull Screen=1\nbBorderless=0\n");
        assert!(!prepare(&game).unwrap());
        assert!(!has_backup(&game));
        select(&game, Mode::Borderless).unwrap();
        fs::write(&path, WINDOWED).unwrap();
        undo(&game).unwrap();
        assert_eq!(fs::read(path).unwrap(), WINDOWED);
    }
}
