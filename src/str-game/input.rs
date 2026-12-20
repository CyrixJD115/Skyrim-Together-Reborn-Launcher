//! Explicit input mode changes for Skyrim. Never switch devices during install.
use crate::preferences::{self, prefs, Ini};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Keyboard,
    Controller,
    Restore,
}

fn backup_path(path: &Path) -> PathBuf {
    preferences::backup_path(path, ".str-launcher-backup")
}

pub fn has_backup(game: &Path) -> bool {
    prefs(game).is_ok_and(|p| backup_path(&p).is_file())
}

pub fn status(game: &Path) -> Result<String, String> {
    let path = prefs(game)?;
    let ini = Ini::load(&path)?;
    Ok(match ini.flag("MAIN", "bGamepadEnable")? {
        Some(true) => "Controller enabled. A connected or virtual gamepad can take over keyboard and mouse input.",
        Some(false) => "Keyboard and mouse selected. Skyrim’s controller input is off.",
        None => "Default input mode. Select keyboard and mouse if Skyrim shows controller prompts.",
    }.into())
}

pub fn apply(game: &Path, action: Action) -> Result<String, String> {
    let path = prefs(game)?;
    let backup = backup_path(&path);
    if action == Action::Restore {
        preferences::restore(&path, &backup, "MAIN", &["bGamepadEnable"])?;
    } else if !preferences::update(
        &path,
        &backup,
        "MAIN",
        &[("bGamepadEnable", action == Action::Controller)],
    )? {
        return Ok("Skyrim already uses this input setting.".into());
    }
    Ok(format!(
        "{} Start Skyrim again to apply the change. Backup saved at {}",
        match action {
            Action::Keyboard => "Keyboard and mouse selected.",
            Action::Controller => "Controller enabled.",
            Action::Restore => "Original input setting restored.",
        },
        backup.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture(bytes: &[u8]) -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("steamapps/common/Skyrim Special Edition");
        let folder = root.path().join("steamapps/compatdata/489830/pfx/drive_c/users/steamuser/My Documents/My Games/Skyrim Special Edition");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("skyrimprefs.INI");
        fs::write(&path, bytes).unwrap();
        (root, game, path)
    }

    #[test]
    fn edit_preserves_case_comments_bom_crlf_and_game_changes() {
        let before = b"\xef\xbb\xbf[Controls]\r\nbGamepadEnable=1\r\n[Main]\r\n; keep\r\n bGamePadEnable = 1 ; hi\r\n[Display]\r\nsize=2";
        let (_dir, game, path) = fixture(before);
        apply(&game, Action::Keyboard).unwrap();
        apply(&game, Action::Keyboard).unwrap();
        assert_eq!(fs::read(backup_path(&path)).unwrap(), before);
        let edited = fs::read_to_string(&path).unwrap();
        let original = std::str::from_utf8(before).unwrap();
        assert_eq!(edited, original.replace("1 ; hi", "0 ; hi"));
        fs::write(&path, edited.replace("size=2", "size=3")).unwrap();
        apply(&game, Action::Restore).unwrap();
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            original.replace("size=2", "size=3")
        );
    }

    #[test]
    fn adds_and_restores_missing_key_or_section_without_loss() {
        for before in [
            b"[MAIN]\nx=\xe9\n[Other]".as_slice(),
            b"[Display]\r\nx=7",
            b"[Main]",
        ] {
            let (_dir, game, path) = fixture(before);
            apply(&game, Action::Keyboard).unwrap();
            assert_eq!(
                Ini::load(&path)
                    .unwrap()
                    .flag("MAIN", "bGamepadEnable")
                    .unwrap(),
                Some(false)
            );
            apply(&game, Action::Controller).unwrap();
            assert_eq!(
                Ini::load(&path)
                    .unwrap()
                    .flag("MAIN", "bGamepadEnable")
                    .unwrap(),
                Some(true)
            );
            apply(&game, Action::Restore).unwrap();
            assert_eq!(fs::read(path).unwrap(), before);
        }
    }

    #[test]
    fn preserves_utf16_and_does_not_touch_unrelated_sections() {
        let bytes: Vec<_> = "\u{feff}[Main]\r\nbGamepadEnable=1\r\n; 日本語"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let (_dir, game, path) = fixture(&bytes);
        apply(&game, Action::Keyboard).unwrap();
        assert_eq!(
            Ini::load(&path)
                .unwrap()
                .flag("MAIN", "bGamepadEnable")
                .unwrap(),
            Some(false)
        );
        apply(&game, Action::Restore).unwrap();
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn refuses_missing_or_ambiguous_preferences() {
        let before = b"[MAIN]\nbGamepadEnable=0\nbGamepadEnable=1\n";
        let (_dir, game, path) = fixture(before);
        assert!(apply(&game, Action::Keyboard).is_err());
        assert_eq!(fs::read(&path).unwrap(), before);
        fs::remove_file(&path).unwrap();
        assert!(apply(&game, Action::Keyboard).is_err());
        assert!(!path.exists());
        assert!(!has_backup(&game));
    }
}
