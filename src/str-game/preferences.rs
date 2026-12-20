//! Small, lossless edits to Boolean flags in an existing SkyrimPrefs.ini.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub fn prefs(game: &Path) -> Result<PathBuf, String> {
    crate::plugins::preferences_path(game)
        .ok_or_else(|| "SkyrimPrefs.ini is missing. Start Skyrim normally, reach the main menu and exit, then refresh.".into())
}

/// Keep the original BOM, non-ASCII bytes, spacing, inline comments and
/// line endings. Only ASCII syntax is interpreted in legacy code pages.
pub struct Ini {
    text: String,
    bom: &'static [u8],
}

impl Ini {
    pub fn load(path: &Path) -> Result<Self, String> {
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

    pub fn flag(&self, group: &str, key: &str) -> Result<Option<bool>, String> {
        let mut found = None;
        let mut active = false;
        for line in self.text.lines() {
            if let Some(name) = section(line) {
                active = name.eq_ignore_ascii_case(group);
            } else if active {
                if let Some(value) = value(line, key) {
                    if found.is_some() {
                        return Err(format!("Multiple {key} entries in [{group}]. Keep only one in SkyrimPrefs.ini."));
                    }
                    found = Some(match value {
                        "1" => true,
                        "0" => false,
                        _ => {
                            return Err(format!(
                                "Expected {key}=0 or 1 in [{group}] in SkyrimPrefs.ini."
                            ))
                        }
                    });
                }
            }
        }
        Ok(found)
    }

    fn set(&mut self, group: &str, key: &str, enabled: Option<bool>) {
        let eol = if self.text.contains("\r\n") {
            "\r\n"
        } else {
            "\n"
        };
        let mut insert = None;
        let mut active = false;
        let mut offset = 0;
        for line in self.text.split_inclusive('\n') {
            if let Some(name) = section(line) {
                active = name.eq_ignore_ascii_case(group);
                if active {
                    insert = Some(offset + line.len());
                }
            } else if active {
                if let Some(old) = value(line, key) {
                    if let Some(on) = enabled {
                        let start = offset + line.len()
                            - line.split_once('=').unwrap().1.trim_start().len();
                        self.text
                            .replace_range(start..start + old.len(), if on { "1" } else { "0" });
                    } else {
                        self.text.replace_range(offset..offset + line.len(), "");
                    }
                    return;
                }
            }
            offset += line.len();
        }
        let Some(on) = enabled else { return };
        let pos = insert.unwrap_or(self.text.len());
        let mut add = String::new();
        if !self.text[..pos].ends_with('\n') {
            add.push_str(eol);
        }
        if insert.is_none() {
            add.push_str(&format!("[{group}]{eol}"));
        }
        add.push_str(&format!("{key}={}{eol}", u8::from(on)));
        self.text.insert_str(pos, &add);
    }
}

fn section(line: &str) -> Option<&str> {
    Some(
        line.trim_start()
            .strip_prefix('[')?
            .split_once(']')?
            .0
            .trim(),
    )
}

fn value<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = line.split_once('=')?;
    name.trim()
        .eq_ignore_ascii_case(key)
        .then(|| value.split([';', '#']).next().unwrap_or_default().trim())
}

pub fn backup_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Validate all keys before the first write. Reuse the original backup across
/// repeated launches and avoid rewriting the INI if the mode already matches.
pub fn update(
    path: &Path,
    backup: &Path,
    group: &str,
    flags: &[(&str, bool)],
) -> Result<bool, String> {
    let target = path.canonicalize().map_err(|e| e.to_string())?;
    let mut ini = Ini::load(&target)?;
    let original = ini.bytes();
    for &(key, on) in flags {
        if ini.flag(group, key)? != Some(on) {
            ini.set(group, key, Some(on));
        }
    }
    let edited = ini.bytes();
    if edited == original {
        return Ok(false);
    }
    writable(&target)?;
    if backup.try_exists().map_err(|e| e.to_string())? {
        let saved = Ini::load(backup)?;
        for (key, _) in flags {
            saved.flag(group, key)?;
        }
    } else {
        let mut tmp =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("Missing profile folder")?)
                .map_err(|e| e.to_string())?;
        tmp.write_all(&original)
            .map_err(|e| format!("Preferences backup failed: {e}"))?;
        tmp.persist_noclobber(backup)
            .map_err(|e| format!("Preferences backup failed: {e}"))?;
    }
    crate::paths::atomic_write(&target, &edited)?;
    Ok(true)
}

/// Restore just the managed keys. Only use the complete backup if recreating
/// the edit from it reproduces the current file byte for byte.
pub fn restore(path: &Path, backup: &Path, group: &str, keys: &[&str]) -> Result<(), String> {
    let target = path.canonicalize().map_err(|e| e.to_string())?;
    let mut ini = Ini::load(&target)?;
    let original = ini.bytes();
    let mut saved = Ini::load(backup)?;
    let before = saved.bytes();
    for key in keys {
        let current = ini.flag(group, key)?;
        let old = saved.flag(group, key)?;
        ini.set(group, key, old);
        saved.set(group, key, current);
    }
    let restored = if saved.bytes() == original {
        before
    } else {
        ini.bytes()
    };
    if restored != original {
        writable(&target)?;
        crate::paths::atomic_write(&target, &restored)?;
    }
    Ok(())
}

fn writable(path: &Path) -> Result<(), String> {
    if path
        .metadata()
        .map_err(|e| e.to_string())?
        .permissions()
        .readonly()
    {
        return Err(
            "SkyrimPrefs.ini is read-only. Close Skyrim and check file permissions.".into(),
        );
    }
    Ok(())
}
