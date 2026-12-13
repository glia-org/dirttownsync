//! Game reader (spec §4): folders, saves, backups, log, build, language, mods.

pub mod header;
pub mod log;
pub mod process;
pub mod slots;
pub mod steam;
pub mod words;

use dts_api::Language;
use std::path::{Path, PathBuf};

/// Where one Steam account's game files are.
#[derive(Debug, Clone)]
pub struct GamePaths {
    /// `%APPDATA%\Dirt Town\<account id>\`.
    pub account_dir: PathBuf,
    pub account_id: String,
    /// `%APPDATA%\Dirt Town\dirttown.log`.
    pub log: PathBuf,
}

impl GamePaths {
    pub fn from_account_dir(dir: PathBuf) -> Self {
        let account_id = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let log = dir.parent().map(|p| p.join("dirttown.log")).unwrap_or_else(|| dir.join("dirttown.log"));
        GamePaths { account_dir: dir, account_id, log }
    }
    pub fn saves(&self) -> PathBuf {
        self.account_dir.join("saves")
    }
    pub fn backups(&self) -> PathBuf {
        self.account_dir.join("backup")
    }
    pub fn mods(&self) -> PathBuf {
        self.account_dir.join("mods")
    }
    pub fn settings(&self) -> PathBuf {
        self.account_dir.join("settings.machine.toml")
    }
    pub fn account_number(&self) -> Option<u64> {
        self.account_id.parse().ok()
    }
}

/// `%APPDATA%\Dirt Town` on Windows; Proton's prefix in each Steam library elsewhere.
pub fn game_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        roots.push(PathBuf::from(appdata).join("Dirt Town"));
    }
    if !cfg!(windows) {
        if let Some(steam) = steam::steam_dir() {
            for lib in steam::libraries(&steam) {
                roots.push(
                    lib.join("steamapps/compatdata")
                        .join(steam::APP_ID.to_string())
                        .join("pfx/drive_c/users/steamuser/AppData/Roaming/Dirt Town"),
                );
            }
        }
    }
    roots
}

fn newest_save_time(saves: &Path) -> Option<std::time::SystemTime> {
    let mut best = std::fs::metadata(saves).and_then(|m| m.modified()).ok();
    for e in std::fs::read_dir(saves).ok()?.flatten() {
        if let Ok(t) = e.metadata().and_then(|m| m.modified()) {
            if best.is_none_or(|b| t > b) {
                best = Some(t);
            }
        }
    }
    best
}

/// The account whose `saves\` changed most recently; `DTS_GAME_DIR` names one directly.
pub fn find_account(override_dir: Option<&Path>) -> Option<GamePaths> {
    if let Some(d) = override_dir {
        return Some(GamePaths::from_account_dir(d.to_path_buf()));
    }
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for root in game_roots() {
        let Ok(rd) = std::fs::read_dir(&root) else { continue };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.is_empty() || !name.bytes().all(|b| b.is_ascii_digit()) || !e.path().is_dir() {
                continue;
            }
            let t = newest_save_time(&e.path().join("saves")).unwrap_or(std::time::UNIX_EPOCH);
            if best.as_ref().is_none_or(|(bt, _)| t > *bt) {
                best = Some((t, e.path()));
            }
        }
    }
    best.map(|(_, p)| GamePaths::from_account_dir(p))
}

/// `language` in `settings.machine.toml`: `de` → German game words, anything else English.
pub fn game_language(settings_file: &Path) -> Option<Language> {
    let text = std::fs::read_to_string(settings_file).ok()?;
    let re = regex::Regex::new(r#"(?m)^\s*language\s*=\s*"([^"]*)""#).unwrap();
    let lang = re.captures(&text)?[1].to_ascii_lowercase();
    Some(if lang == "de" || lang.starts_with("de_") || lang.starts_with("de-") { Language::De } else { Language::En })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_from_settings() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("settings.machine.toml");
        std::fs::write(&f, "graphics = \"ultra\"\nlanguage = \"de\"\n").unwrap();
        assert_eq!(game_language(&f), Some(Language::De));
        std::fs::write(&f, "language = \"en\"\n").unwrap();
        assert_eq!(game_language(&f), Some(Language::En));
        assert_eq!(game_language(&d.path().join("missing")), None);
    }
}
