//! Explicit input mode changes for Skyrim. Never switch devices during install.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Keyboard,
    Controller,
    Restore,
}

fn backup_path(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".str-launcher-backup");
    PathBuf::from(name)
}

fn prefs(game: &Path) -> Result<PathBuf, String> {
    crate::plugins::preferences_path(game)
        .ok_or_else(|| "SkyrimPrefs.ini is missing. Start Skyrim normally, reach the main menu and exit, then refresh.".into())
}

pub fn has_backup(game: &Path) -> bool {
    prefs(game).is_ok_and(|p| backup_path(&p).is_file())
}

pub fn status(game: &Path) -> Result<String, String> {
    let path = prefs(game)?;
    let ini = Ini::load(&path)?;
    Ok(match ini.setting()? {
        Some(true) => "Controller enabled. A connected or virtual gamepad can take over keyboard and mouse input.",
        Some(false) => "Keyboard and mouse selected. Skyrim’s controller input is off.",
        None => "Default input mode. Select keyboard and mouse if Skyrim shows controller prompts.",
    }.into())
}

/// Keep the original BOM, non-ASCII bytes, spacing, inline comments and
/// line endings. Only ASCII syntax is interpreted in legacy code pages.
struct Ini {
    text: String,
    bom: &'static [u8],
}

impl Ini {
    fn load(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path).map_err(|e| format!("Read {}: {e}", path.display()))?;
        if bytes.is_empty() || bytes.starts_with(&[0xfe, 0xff]) {
            return Err(
                "Empty or unsupported SkyrimPrefs.ini. Run Skyrim once to regenerate it.".into(),
            );
        }
        if let Some(data) = bytes.strip_prefix(&[0xff, 0xfe]) {
            if data.len() % 2 != 0 {
                return Err("Truncated UTF-16 SkyrimPrefs.ini".into());
            }
            let words = data
                .chunks_exact(2)
                .map(|b| u16::from_le_bytes([b[0], b[1]]))
                .collect::<Vec<_>>();
            let text = String::from_utf16(&words).map_err(|e| e.to_string())?;
            return Ok(Self {
                text,
                bom: &[0xff, 0xfe],
            });
        }
        if bytes.contains(&0) {
            return Err("Unknown SkyrimPrefs.ini encoding. The file was left unchanged.".into());
        }
        let bom: &'static [u8] = if bytes.starts_with(b"\xef\xbb\xbf") {
            b"\xef\xbb\xbf"
        } else {
            b""
        };
        Ok(Self {
            text: bytes[bom.len()..].iter().copied().map(char::from).collect(),
            bom,
        })
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = self.bom.to_vec();
        if self.bom == [0xff, 0xfe] {
            bytes.extend(self.text.encode_utf16().flat_map(u16::to_le_bytes));
        } else {
            bytes.extend(self.text.chars().map(|c| c as u8));
        }
        bytes
    }

    fn setting(&self) -> Result<Option<bool>, String> {
        let mut found = None;
        let mut main = false;
        for line in self.text.lines() {
            if let Some(active) = section(line) {
                main = active;
            } else if main {
                if let Some(value) = value(line) {
                    if found.is_some() {
                        return Err("Multiple bGamepadEnable entries in [MAIN]. Keep only one before changing input.".into());
                    }
                    found =
                        Some(match value {
                            "1" => true,
                            "0" => false,
                            _ => return Err(
                                "Expected bGamepadEnable=0 or 1 in [MAIN]. Check SkyrimPrefs.ini."
                                    .into(),
                            ),
                        });
                }
            }
        }
        Ok(found)
    }

    fn set(&mut self, enabled: bool) {
        let number = if enabled { "1" } else { "0" };
        let eol = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut insert = None;
        let mut main = false;
        let mut offset = 0;
        for line in self.text.split_inclusive('\n') {
            if let Some(active) = section(line) {
                main = active;
                if main {
                    insert = Some(offset + line.len())
                }
            } else if main {
                if let Some(old) = value(line) {
                    let start =
                        offset + line.len() - line.split_once('=').unwrap().1.trim_start().len();
                    self.text.replace_range(start..start + old.len(), number);
                    return;
                }
            }
            offset += line.len();
        }
        let pos = insert.unwrap_or(self.text.len());
        let mut add = String::new();
        if !self.text[..pos].ends_with('\n') {
            add.push_str(eol);
        }
        if insert.is_none() {
            add.push_str(&format!("[MAIN]{eol}"));
        }
        add.push_str(&format!("bGamepadEnable={number}{eol}"));
        self.text.insert_str(pos, &add);
    }
}

fn section(line: &str) -> Option<bool> {
    let header = line.trim_start().strip_prefix('[')?.split_once(']')?.0;
    Some(header.trim().eq_ignore_ascii_case("MAIN"))
}

fn value(line: &str) -> Option<&str> {
    let (key, value) = line.split_once('=')?;
    key.trim()
        .eq_ignore_ascii_case("bGamepadEnable")
        .then(|| value.split([';', '#']).next().unwrap_or_default().trim())
}

pub fn apply(game: &Path, action: Action) -> Result<String, String> {
    let path = prefs(game)?;
    let backup = backup_path(&path);
    let target = path.canonicalize().map_err(|e| e.to_string())?;
    if target
        .metadata()
        .map_err(|e| e.to_string())?
        .permissions()
        .readonly()
    {
        return Err(
            "SkyrimPrefs.ini is read-only. Close Skyrim and check file permissions.".into(),
        );
    }
    let mut ini = Ini::load(&target)?;
    let current = ini.setting()?;
    let original = ini.bytes();
    if action == Action::Restore {
        let mut saved = Ini::load(&backup)?;
        if let Some(enabled) = saved.setting()? {
            // The game may have saved new graphics/audio settings since the fix.
            ini.set(enabled);
        } else {
            let bytes = saved.bytes();
            saved.set(current.ok_or("Input setting has already been removed.")?);
            if saved.bytes() != original {
                return Err(format!(
                    "Other settings changed since the backup. Review {} before restoring manually.",
                    backup.display()
                ));
            }
            crate::paths::atomic_write(&target, &bytes)?;
            return Ok("Original input defaults restored.".into());
        }
    } else {
        let enabled = action == Action::Controller;
        if current == Some(enabled) {
            return Ok("Skyrim already uses this input setting.".into());
        }
        if !backup.try_exists().map_err(|e| e.to_string())? {
            let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap())
                .map_err(|e| e.to_string())?;
            tmp.write_all(&original)
                .map_err(|e| format!("Input backup failed: {e}"))?;
            tmp.persist_noclobber(&backup)
                .map_err(|e| format!("Input backup failed: {e}"))?;
        } else {
            Ini::load(&backup)?.setting()?;
        }
        ini.set(enabled);
    }
    crate::paths::atomic_write(&target, &ini.bytes())?;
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
            assert_eq!(Ini::load(&path).unwrap().setting().unwrap(), Some(false));
            apply(&game, Action::Controller).unwrap();
            assert_eq!(Ini::load(&path).unwrap().setting().unwrap(), Some(true));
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
        assert_eq!(Ini::load(&path).unwrap().setting().unwrap(), Some(false));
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
