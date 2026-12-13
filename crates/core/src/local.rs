//! Local state on this PC (spec §3): app data folder, device, settings, worlds index, crews,
//! secrets.

use crate::util::{fmt_time, new_id, now, read_json, write_json_atomic};
use dts_api::{CrewAddress, Settings};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// `%APPDATA%\Dirt Town Sync\` (Windows), `$XDG_DATA_HOME/dirttown-sync/` elsewhere;
/// `DTS_DATA_DIR` overrides (test instances).
pub fn default_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("DTS_DATA_DIR") {
        return PathBuf::from(d);
    }
    if cfg!(windows) {
        if let Ok(a) = std::env::var("APPDATA") {
            return PathBuf::from(a).join("Dirt Town Sync");
        }
    }
    let xdg = std::env::var("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".local/share"));
    xdg.join("dirttown-sync")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceFile {
    pub device: String,
    pub created_at: String,
}

/// One world known on this PC (`worlds.json`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalWorld {
    pub world: String,
    pub crew: Option<String>,
    pub site: String,
    pub slot: Option<String>,
    pub slot_created_by_app: bool,
    pub name: Option<String>,
    pub name_is_suggested: bool,
    pub started_at: String,
    pub last_sha256: String,
    pub last_version: Option<String>,
    pub copy_of: Option<String>,
    pub superseded_slots: Vec<String>,
    /// Slots of this world whose file is gone from the saves folder (deleted in the game, or
    /// the name taken by another save). Their backups stay listed as versions.
    #[serde(default)]
    pub gone_slots: Vec<String>,
    /// Taken off the list on this PC. A shared world's record stays so the crew's copy is not
    /// placed again; it is never shown.
    #[serde(default)]
    pub removed: bool,
    /// Shared with a crew once and stopped on this PC. Removing it from the list then keeps
    /// a hidden record, so the crew's copy is not placed here again.
    #[serde(default)]
    pub was_shared: bool,
    /// The crew this world was last shared with and its version there when sharing stopped:
    /// sharing it again with that crew continues that version.
    #[serde(default)]
    pub unshared_from: Option<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrewRecord {
    #[serde(flatten)]
    pub address: CrewAddress,
    pub joined_at: String,
}

pub struct LocalState {
    pub dir: PathBuf,
}

impl LocalState {
    pub fn open(dir: &Path) -> std::io::Result<Self> {
        std::fs::create_dir_all(dir.join("crews"))?;
        Ok(LocalState { dir: dir.to_path_buf() })
    }

    pub fn device(&self) -> std::io::Result<String> {
        let p = self.dir.join("device.json");
        if let Some(d) = read_json::<DeviceFile>(&p) {
            return Ok(d.device);
        }
        let d = DeviceFile { device: new_id(), created_at: fmt_time(now()) };
        write_json_atomic(&p, &d)?;
        Ok(d.device)
    }

    pub fn settings(&self) -> Settings {
        let mut s: Settings = read_json(&self.dir.join("settings.json")).unwrap_or_default();
        // Earlier versions defaulted "start with Windows" to on without acting on it. Once, on the first
        // start of this version, a stored "on" is reset to off (it was never the user's choice).
        let marker = self.dir.join("autostart-default-reset");
        if !marker.exists() {
            if s.start_with_system {
                s.start_with_system = false;
                let _ = self.save_settings(&s);
            }
            let _ = std::fs::write(&marker, b"");
        }
        s
    }
    pub fn save_settings(&self, s: &Settings) -> std::io::Result<()> {
        write_json_atomic(&self.dir.join("settings.json"), s)
    }

    pub fn worlds(&self) -> Vec<LocalWorld> {
        read_json(&self.dir.join("worlds.json")).unwrap_or_default()
    }
    pub fn save_worlds(&self, w: &[LocalWorld]) -> std::io::Result<()> {
        write_json_atomic(&self.dir.join("worlds.json"), &w)
    }

    pub fn crews(&self) -> Vec<CrewRecord> {
        let mut out = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.dir.join("crews")) {
            for e in rd.flatten() {
                if e.path().extension().is_some_and(|x| x == "json") {
                    out.extend(read_json::<CrewRecord>(&e.path()));
                }
            }
        }
        out.sort_by(|a, b| a.joined_at.cmp(&b.joined_at));
        out
    }
    pub fn save_crew(&self, c: &CrewRecord) -> std::io::Result<()> {
        write_json_atomic(&self.dir.join("crews").join(format!("{}.json", c.address.crew)), c)
    }
    pub fn delete_crew(&self, crew: &str) {
        let _ = std::fs::remove_file(self.dir.join("crews").join(format!("{crew}.json")));
    }

    pub fn save_claims<T: Serialize>(&self, claims: &T) -> std::io::Result<()> {
        write_json_atomic(&self.dir.join("claims.json"), claims)
    }
    /// The claim written by `save_claims`: crew, world, since, taken over from.
    pub fn claims(&self) -> Option<(String, String, String, Option<String>)> {
        read_json::<Option<(String, String, String, Option<String>)>>(&self.dir.join("claims.json")).flatten()
    }
}

/// Where secrets go: the system's credential store, or — for test instances started with
/// `DTS_DATA_DIR` — a plainly named file in their data folder.
#[derive(Debug, Clone)]
pub enum Secrets {
    Keyring,
    File(PathBuf),
}

pub const TEST_SECRETS_FILE: &str = "secrets-TEST-INSTANCE-NOT-PROTECTED.json";
const SERVICE: &str = "dirttown-sync";

impl Secrets {
    /// Keyring normally; the file when `DTS_DATA_DIR` is set.
    pub fn for_data_dir(dir: &Path) -> Self {
        if std::env::var_os("DTS_DATA_DIR").is_some() {
            Secrets::File(dir.join(TEST_SECRETS_FILE))
        } else {
            Secrets::Keyring
        }
    }

    fn read_file(p: &Path) -> BTreeMap<String, String> {
        read_json(p).unwrap_or_default()
    }

    pub fn get(&self, account: &str) -> Option<String> {
        match self {
            Secrets::File(p) => Self::read_file(p).get(account).cloned(),
            Secrets::Keyring => keyring::Entry::new(SERVICE, account).ok()?.get_password().ok(),
        }
    }

    pub fn set(&self, account: &str, value: &str) -> Result<(), String> {
        match self {
            Secrets::File(p) => {
                let mut m = Self::read_file(p);
                m.insert(account.to_string(), value.to_string());
                write_json_atomic(p, &m).map_err(|e| e.to_string())
            }
            Secrets::Keyring => keyring::Entry::new(SERVICE, account)
                .and_then(|e| e.set_password(value))
                .map_err(|e| e.to_string()),
        }
    }

    pub fn delete(&self, account: &str) {
        match self {
            Secrets::File(p) => {
                let mut m = Self::read_file(p);
                if m.remove(account).is_some() {
                    let _ = write_json_atomic(p, &m);
                }
            }
            Secrets::Keyring => {
                if let Ok(e) = keyring::Entry::new(SERVICE, account) {
                    let _ = e.delete_credential();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_with_system_is_off_by_default_and_reset_once() {
        let d = tempfile::tempdir().unwrap();
        let s = LocalState::open(d.path()).unwrap();
        assert!(!s.settings().start_with_system);
        let d = tempfile::tempdir().unwrap();
        let s = LocalState::open(d.path()).unwrap();
        // A file written by an older version, with the old default.
        std::fs::write(d.path().join("settings.json"), r#"{"start_with_system":true,"share_new_automatically":false,"language":null}"#).unwrap();
        assert!(!s.settings().start_with_system);
        // The user turns it on afterwards: it stays on.
        let mut on = s.settings();
        on.start_with_system = true;
        s.save_settings(&on).unwrap();
        assert!(s.settings().start_with_system);
    }

    #[test]
    fn device_id_is_kept_and_files_round_trip() {
        let d = tempfile::tempdir().unwrap();
        let s = LocalState::open(d.path()).unwrap();
        let id = s.device().unwrap();
        assert_eq!(id.len(), 26);
        assert_eq!(s.device().unwrap(), id);
        let w = LocalWorld {
            world: new_id(),
            crew: None,
            site: "valley".into(),
            slot: Some("valley.save".into()),
            slot_created_by_app: false,
            name: None,
            name_is_suggested: true,
            started_at: fmt_time(now()),
            last_sha256: "ab".into(),
            last_version: None,
            copy_of: None,
            superseded_slots: vec![],
            gone_slots: vec![],
            removed: false,
            was_shared: false,
            unshared_from: None,
        };
        s.save_worlds(std::slice::from_ref(&w)).unwrap();
        assert_eq!(s.worlds(), vec![w]);
        let sec = Secrets::File(d.path().join(TEST_SECRETS_FILE));
        sec.set("c:device-key", "k").unwrap();
        assert_eq!(sec.get("c:device-key").as_deref(), Some("k"));
        sec.delete("c:device-key");
        assert_eq!(sec.get("c:device-key"), None);
    }
}
