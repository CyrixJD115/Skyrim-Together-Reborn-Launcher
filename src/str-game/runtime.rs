//! Skyrim runtime, STR download variant and Address Library must agree.
//! The two 1.8.4 clients have the same mod version but different targets.
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::manifest::{embedded, GameVersionRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Client {
    Main,
    Legacy,
}

impl Client {
    pub fn instructions(self) -> &'static str {
        match self {
            Self::Main => "Main Files for Skyrim 1.7.104",
            Self::Legacy => {
                "Optional Files → Skyrim Together Reborn for 1.6.1170 (also for 1.6.1179)"
            }
        }
    }
}

pub fn supported(version: &str) -> Result<&'static GameVersionRow, String> {
    let short = version.strip_suffix(".0").unwrap_or(version);
    embedded().game_versions.iter()
        .find(|row| row.runtime == short)
        .ok_or_else(|| format!("Skyrim {version} has no listed STR client. Use Steam 1.7.104, Steam 1.6.1170 or GOG 1.6.1179."))
}

pub fn detect(game_dir: &Path) -> Result<&'static GameVersionRow, String> {
    let version = crate::pe_version::file_version(&game_dir.join("SkyrimSE.exe"))
        .ok_or("Cannot read SkyrimSE.exe version. Verify the game files before installing.")?;
    supported(&version.to_string())
}

/// Current clients contain a NUL-terminated runtime label. Do not guess if
/// a future binary has no label or mentions both targets.
pub fn client_target(exe: &Path) -> Option<Client> {
    let bytes = std::fs::read(exe).ok()?;
    let mut target = None;
    for field in bytes.split(|&b| b == 0) {
        let found = match field {
            b"1.7.104.0" => Client::Main,
            b"1.6.1170.0" | b"1.6.1179.0" => Client::Legacy,
            _ => continue,
        };
        if target.is_some_and(|t| t != found) {
            return None;
        }
        target = Some(found);
    }
    target
}

impl GameVersionRow {
    pub fn validate_client(&self, target: Option<Client>) -> Result<(), String> {
        if target.is_some_and(|c| c != self.client) {
            return Err(format!(
                "Wrong Skyrim Together client for Skyrim {}. Download {} and reinstall.",
                self.runtime,
                self.client.instructions()
            ));
        }
        Ok(())
    }

    pub fn library_file(&self) -> String {
        format!("versionlib-{}-0.bin", self.runtime.replace('.', "-"))
    }

    /// All in One contains many runtimes. The version in the filename and
    /// in the database header must match the game, even for offline ZIPs.
    pub fn address_library(&self, data: &Path) -> Result<PathBuf, String> {
        let name = self.library_file();
        let path = crate::plugins::resolve_file(data, &format!("SKSE/Plugins/{name}"));
        let mut header = [0u8; 20];
        std::fs::File::open(&path).and_then(|mut f| f.read_exact(&mut header))
            .map_err(|e| format!("Missing or unreadable {name} ({e}). Install Address Library All in One for Skyrim {}.", self.runtime))?;
        let version = header[4..]
            .chunks_exact(4)
            .map(|b| u32::from_le_bytes(b.try_into().unwrap()).to_string())
            .collect::<Vec<_>>()
            .join(".");
        if format!("{}.0", self.runtime) != version {
            return Err(format!(
                "{name} contains data for {version}. Download Address Library All in One again."
            ));
        }
        Ok(path)
    }
}

#[cfg(test)]
pub fn test_library() -> Vec<u8> {
    [5u32, 1, 7, 104, 0]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_runtimes_match() {
        assert_eq!(supported("1.7.104.0").unwrap().client, Client::Main);
        assert_eq!(supported("1.6.1170").unwrap().client, Client::Legacy);
        assert_eq!(supported("1.6.1179.0").unwrap().client, Client::Legacy);
        for version in ["1.6.640", "1.7.99", "1.7.104.1", "1.7.200", "garbage"] {
            assert!(supported(version).is_err());
        }
    }

    #[test]
    fn wrong_library_or_client_is_detected() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path();
        let plugins = data.join("skse/plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        let game = supported("1.7.104").unwrap();
        std::fs::write(plugins.join("versionlib-1-6-1170-0.bin"), test_library()).unwrap();
        assert!(game.address_library(data).is_err());
        let file = plugins.join("VersionLib-1-7-104-0.BIN");
        std::fs::write(&file, [0; 20]).unwrap();
        assert!(game.address_library(data).is_err());
        std::fs::write(&file, test_library()).unwrap();
        assert_eq!(
            std::fs::read(game.address_library(data).unwrap()).unwrap(),
            test_library()
        );
        let exe = data.join("SkyrimTogether.exe");
        std::fs::write(&exe, b"\0\x001.6.1170.0\0").unwrap();
        assert!(game.validate_client(client_target(&exe)).is_err());
        std::fs::write(&exe, b"\0\x001.7.104.0\0").unwrap();
        assert!(game.validate_client(client_target(&exe)).is_ok());
    }
}
