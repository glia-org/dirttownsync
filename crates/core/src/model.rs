//! Crew storage layout and file formats (spec §5.2).

use dts_api::ModRef;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CrewFile {
    pub layout: u32,
    pub name: String,
    pub created_at: String,
    pub created_by: String,
    /// The crew ID (not in the spec's list; lets a joiner learn it from the folder).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crew: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GameFacts {
    pub version: Option<String>,
    pub build: Option<String>,
    pub steam_build: Option<u64>,
    pub steam_target_build: Option<u64>,
    pub branch: Option<String>,
    pub data_stamp: Option<String>,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ModFact {
    pub id: String,
    /// Display name (not in the spec's list; needed for difference lines).
    #[serde(default)]
    pub name: String,
    pub fingerprint: String,
    pub workshop_item: Option<u64>,
    pub workshop_updated: Option<u64>,
}

impl ModFact {
    pub fn from_ref(m: &ModRef, workshop_updated: Option<u64>) -> Self {
        ModFact { id: m.id.clone(), name: m.name.clone(), fingerprint: m.fingerprint.clone(), workshop_item: m.workshop_item, workshop_updated }
    }
    pub fn to_ref(&self) -> ModRef {
        ModRef {
            id: self.id.clone(),
            name: if self.name.is_empty() { self.id.clone() } else { self.name.clone() },
            fingerprint: self.fingerprint.clone(),
            workshop_item: self.workshop_item,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberFile {
    pub device: String,
    pub name: String,
    pub app_version: String,
    pub platform: String,
    pub last_seen: String,
    pub game: GameFacts,
    pub mods: Vec<ModFact>,
    pub lobby: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldFile {
    pub world: String,
    pub site: String,
    pub recipe: String,
    pub ground_stamp: String,
    pub name: String,
    pub created_by: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NameFile {
    pub name: String,
    pub device: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VersionFile {
    pub world: String,
    pub parent: Option<String>,
    pub sha256: String,
    pub size: u64,
    pub tick: u64,
    pub format: u32,
    pub game: GameFacts,
    pub mods: Vec<ModFact>,
    pub device: String,
    pub player: String,
    pub with: Option<Vec<String>>,
    pub uploaded_at: String,
    /// Played as host (not in the spec's list; shown as "hosted").
    #[serde(default)]
    pub hosted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChoiceFile {
    pub chosen: String,
    pub others: Vec<String>,
    pub device: String,
    pub at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ClaimFile {
    pub device: String,
    pub world: Option<String>,
    pub since: String,
    pub renewed_at: String,
    pub taken_over_from: Option<String>,
}

pub fn version_path(world: &str, tick: u64, device: &str, sha: &str) -> String {
    format!("worlds/{world}/v/{tick:010}-{device}-{}.json", &sha[..8.min(sha.len())])
}
pub fn blob_path(world: &str, sha: &str) -> String {
    format!("worlds/{world}/blobs/{sha}.save")
}
pub fn world_path(world: &str) -> String {
    format!("worlds/{world}/world.json")
}
pub fn member_path(device: &str) -> String {
    format!("members/{device}.json")
}
pub fn baton_path(device: &str) -> String {
    format!("batons/{device}.json")
}

/// What a crew path is.
#[derive(Debug, PartialEq, Eq)]
pub enum PathKind<'a> {
    Crew,
    Member(&'a str),
    Baton(&'a str),
    World(&'a str),
    Name(&'a str),
    Version(&'a str),
    Blob(&'a str, &'a str),
    Choice(&'a str),
    Other,
}

pub fn classify<'a>(path: &'a str) -> PathKind<'a> {
    let parts: Vec<&str> = path.split('/').collect();
    let json_stem = |s: &'a str| -> Option<&'a str> { s.strip_suffix(".json") };
    match parts.as_slice() {
        ["crew.json"] => PathKind::Crew,
        ["members", f] => json_stem(f).map(PathKind::Member).unwrap_or(PathKind::Other),
        ["batons", f] => json_stem(f).map(PathKind::Baton).unwrap_or(PathKind::Other),
        ["worlds", w, "world.json"] => PathKind::World(w),
        ["worlds", w, "name", f] if f.ends_with(".json") => PathKind::Name(w),
        ["worlds", w, "v", f] if f.ends_with(".json") => PathKind::Version(w),
        ["worlds", w, "blobs", f] => f.strip_suffix(".save").map(|s| PathKind::Blob(w, s)).unwrap_or(PathKind::Other),
        ["worlds", w, "choice", f] if f.ends_with(".json") => PathKind::Choice(w),
        _ => PathKind::Other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        let p = version_path("W", 5029, "D", "abcdef0123456789");
        assert_eq!(p, "worlds/W/v/0000005029-D-abcdef01.json");
        assert_eq!(classify(&p), PathKind::Version("W"));
        assert_eq!(classify("worlds/W/blobs/ab.save"), PathKind::Blob("W", "ab"));
        assert_eq!(classify("batons/D.json"), PathKind::Baton("D"));
        assert_eq!(classify("managers.json"), PathKind::Other);
    }
}
