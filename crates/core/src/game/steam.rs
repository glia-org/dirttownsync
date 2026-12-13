//! Steam files (spec §4.1, §4.6): app manifest, libraries, login users, Workshop, mods.

use dts_api::ModRef;
use regex::Regex;
use std::path::{Path, PathBuf};

pub const APP_ID: u64 = 5275590;
const STEAM_ID64_BASE: u64 = 76561197960265728;

/// All `"key" "value"` pairs of a VDF text, in order, keys lower-cased, `\\` unescaped.
pub fn vdf_pairs(text: &str) -> Vec<(String, String)> {
    let re = Regex::new(r#""([^"]+)"[ \t]+"((?:[^"\\]|\\.)*)""#).unwrap();
    re.captures_iter(text).map(|c| (c[1].to_ascii_lowercase(), c[2].replace("\\\\", "\\"))).collect()
}

pub fn vdf_value(text: &str, key: &str) -> Option<String> {
    let key = key.to_ascii_lowercase();
    vdf_pairs(text).into_iter().find(|(k, _)| *k == key).map(|(_, v)| v)
}

/// The text of the `{ … }` block that follows `"name"`.
pub fn vdf_block<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let at = text.find(&format!("\"{name}\""))?;
    let rest = &text[at..];
    let open = rest.find('{')?;
    let mut depth = 0;
    for (i, ch) in rest[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&rest[open..open + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Manifest {
    pub build: Option<u64>,
    pub target_build: Option<u64>,
    /// `None` = public branch.
    pub branch: Option<String>,
}

impl Manifest {
    pub fn update_waiting(&self) -> bool {
        matches!((self.build, self.target_build), (Some(a), Some(b)) if a != b && b != 0)
    }
}

pub fn parse_manifest(text: &str) -> Manifest {
    let num = |k| vdf_value(text, k).and_then(|v| v.parse().ok());
    let branch = vdf_block(text, "UserConfig").and_then(|b| vdf_value(b, "BetaKey")).filter(|b| !b.is_empty() && b != "public");
    Manifest { build: num("buildid"), target_build: num("TargetBuildID"), branch }
}

/// Steam's own folder: `DTS_STEAM_DIR`, else the usual place on each system.
pub fn steam_dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("DTS_STEAM_DIR") {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    if let Some(p) = steam_dir_from_registry() {
        return Some(p);
    }
    let candidates: Vec<PathBuf> = if cfg!(windows) {
        let pf = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| r"C:\Program Files (x86)".into());
        vec![PathBuf::from(pf).join("Steam")]
    } else {
        let home = std::env::var("HOME").map(PathBuf::from).unwrap_or_default();
        vec![
            home.join(".local/share/Steam"),
            home.join(".steam/steam"),
            home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
        ]
    };
    candidates.into_iter().find(|p| p.join("steamapps").is_dir())
}

/// Where Steam says it is installed (it may be on any drive): `SteamPath` for this user, else the
/// machine-wide `InstallPath`.
#[cfg(windows)]
fn steam_dir_from_registry() -> Option<PathBuf> {
    use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use winreg::RegKey;
    let usable = |p: String| {
        let p = PathBuf::from(p.replace('/', "\\"));
        p.join("steamapps").is_dir().then_some(p)
    };
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Software\Valve\Steam") {
        if let Some(p) = k.get_value::<String, _>("SteamPath").ok().and_then(usable) {
            return Some(p);
        }
    }
    for sub in [r"SOFTWARE\WOW6432Node\Valve\Steam", r"SOFTWARE\Valve\Steam"] {
        if let Ok(k) = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(sub) {
            if let Some(p) = k.get_value::<String, _>("InstallPath").ok().and_then(usable) {
                return Some(p);
            }
        }
    }
    None
}

/// Every library listed in `libraryfolders.vdf`, Steam's own folder first.
pub fn libraries(steam: &Path) -> Vec<PathBuf> {
    let mut libs = vec![steam.to_path_buf()];
    if let Ok(text) = std::fs::read_to_string(steam.join("steamapps").join("libraryfolders.vdf")) {
        for (k, v) in vdf_pairs(&text) {
            let p = PathBuf::from(v);
            if k == "path" && !libs.contains(&p) {
                libs.push(p);
            }
        }
    }
    libs
}

/// The library that holds the game (its app manifest).
pub fn game_library(steam: &Path) -> Option<PathBuf> {
    libraries(steam).into_iter().find(|l| l.join("steamapps").join(format!("appmanifest_{APP_ID}.acf")).is_file())
}

pub fn read_manifest(library: &Path) -> Manifest {
    std::fs::read_to_string(library.join("steamapps").join(format!("appmanifest_{APP_ID}.acf")))
        .map(|t| parse_manifest(&t))
        .unwrap_or_default()
}

/// Files and folders whose change time says the installation changed: the app manifest, the
/// Workshop state, the mods folder and the Workshop content folder.
pub fn watched(account_mods: Option<&Path>, library: Option<&Path>) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = account_mods.map(|m| m.to_path_buf()).into_iter().collect();
    if let Some(lib) = library {
        let apps = lib.join("steamapps");
        v.push(apps.join(format!("appmanifest_{APP_ID}.acf")));
        v.push(apps.join("workshop").join(format!("appworkshop_{APP_ID}.acf")));
        v.push(apps.join("workshop").join("content").join(APP_ID.to_string()));
    }
    v
}

/// `PersonaName` of the account in `config/loginusers.vdf`.
pub fn persona_name(loginusers: &str, account_id: u64) -> Option<String> {
    let id64 = (STEAM_ID64_BASE + account_id).to_string();
    let block = vdf_block(loginusers, &id64)?;
    vdf_value(block, "PersonaName").filter(|n| !n.is_empty())
}

pub fn read_persona_name(steam: &Path, account_id: u64) -> Option<String> {
    let text = std::fs::read_to_string(steam.join("config").join("loginusers.vdf")).ok()?;
    persona_name(&text, account_id)
}

// ---------------------------------------------------------------- mods

/// sha256 over `<relative path>\t<size>\t<sha256>\n` of all files, sorted by path, with `/`.
pub fn fingerprint(dir: &Path) -> String {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, u64, String)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(meta) = e.metadata() {
                let rel = p.strip_prefix(base).unwrap_or(&p).to_string_lossy().replace('\\', "/");
                let sha = crate::util::sha256_file(&p).unwrap_or_default();
                out.push((rel, meta.len(), sha));
            }
        }
    }
    let mut files = Vec::new();
    walk(dir, dir, &mut files);
    files.sort();
    let mut text = String::new();
    for (p, s, h) in files {
        text.push_str(&format!("{p}\t{s}\t{h}\n"));
    }
    crate::util::sha256_hex(text.as_bytes())
}

fn toml_string(text: &str, key: &str) -> Option<String> {
    let re = Regex::new(&format!(r#"(?m)^\s*{key}\s*=\s*"([^"]*)""#)).ok()?;
    re.captures(text).map(|c| c[1].to_string())
}

pub fn read_mod(dir: &Path, workshop_item: Option<u64>) -> Option<ModRef> {
    if !dir.is_dir() {
        return None;
    }
    let toml = std::fs::read_to_string(dir.join("mod.toml")).unwrap_or_default();
    let folder = dir.file_name()?.to_string_lossy().to_string();
    let id = toml_string(&toml, "id").unwrap_or_else(|| folder.clone());
    let name = toml_string(&toml, "name").unwrap_or_else(|| id.clone());
    Some(ModRef { id, name, fingerprint: fingerprint(dir), workshop_item })
}

/// Mods in the account's `mods\` folder and the game's Workshop items.
pub fn scan_mods(account_mods: Option<&Path>, library: Option<&Path>) -> Vec<ModRef> {
    let mut out = Vec::new();
    if let Some(m) = account_mods {
        if let Ok(rd) = std::fs::read_dir(m) {
            for e in rd.flatten() {
                out.extend(read_mod(&e.path(), None));
            }
        }
    }
    if let Some(lib) = library {
        let ws = lib.join("steamapps").join("workshop").join("content").join(APP_ID.to_string());
        if let Ok(rd) = std::fs::read_dir(ws) {
            for e in rd.flatten() {
                let item = e.file_name().to_string_lossy().parse().ok();
                out.extend(read_mod(&e.path(), item));
            }
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// `timeupdated` of a Workshop item from `appworkshop_5275590.acf`.
pub fn workshop_updated(library: &Path, item: u64) -> Option<u64> {
    let text = std::fs::read_to_string(library.join("steamapps").join("workshop").join(format!("appworkshop_{APP_ID}.acf"))).ok()?;
    let installed = vdf_block(&text, "WorkshopItemsInstalled")?;
    let block = vdf_block(installed, &item.to_string())?;
    vdf_value(block, "timeupdated")?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_fixture() {
        let text = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/appmanifest_5275590.acf")).unwrap();
        let m = parse_manifest(&text);
        assert_eq!(m.build, Some(27290801));
        assert_eq!(m.target_build, Some(27290801));
        assert_eq!(m.branch, None);
        assert!(!m.update_waiting());
        let beta = text.replace("\"TargetBuildID\"\t\t\"27290801\"", "\"TargetBuildID\"\t\t\"27300000\"").replace(
            "\"UserConfig\"\n{\n\t\t\"language\"\t\t\"english\"",
            "\"UserConfig\"\n{\n\t\t\"language\"\t\t\"english\"\n\t\t\"BetaKey\"\t\t\"beta\"",
        );
        let m = parse_manifest(&beta);
        assert!(m.update_waiting());
    }

    #[test]
    fn persona() {
        let text = "\"users\"\n{\n\t\"76561197960265729\"\n\t{\n\t\t\"AccountName\"\t\t\"x\"\n\t\t\"PersonaName\"\t\t\"Anna\"\n\t}\n}\n";
        assert_eq!(persona_name(text, 1).as_deref(), Some("Anna"));
        assert_eq!(persona_name(text, 2), None);
    }

    #[test]
    fn mod_fingerprint_is_stable_and_sees_changes() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("road_kit");
        std::fs::create_dir_all(m.join("parts")).unwrap();
        std::fs::write(m.join("mod.toml"), "id = \"road_kit\"\nname = \"Road Kit\"\n").unwrap();
        std::fs::write(m.join("parts/a.bin"), b"abc").unwrap();
        let a = read_mod(&m, None).unwrap();
        assert_eq!(a.id, "road_kit");
        assert_eq!(a.name, "Road Kit");
        assert_eq!(a.fingerprint, read_mod(&m, None).unwrap().fingerprint);
        std::fs::write(m.join("parts/a.bin"), b"abd").unwrap();
        assert_ne!(a.fingerprint, read_mod(&m, None).unwrap().fingerprint);
        assert_eq!(scan_mods(Some(d.path()), None).len(), 1);
    }
}
