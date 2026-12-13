//! Slot and backup file names (spec §4.3, §4.4).

use chrono::{DateTime, NaiveDateTime, TimeZone, Utc};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotName {
    pub site: String,
    /// `None` for `<site>.save`, else 2, 3, …
    pub n: Option<u32>,
}

fn slot_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?<site>[a-z0-9_]+)(\.(?<n>[2-9]|[1-9][0-9]+))?\.save$").unwrap())
}

fn backup_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(?<slot>.+?)-(?<date>\d{8})-(?<time>\d{6})\.save$").unwrap())
}

pub fn parse_slot(file: &str) -> Option<SlotName> {
    let c = slot_re().captures(file)?;
    Some(SlotName { site: c["site"].to_string(), n: c.name("n").map(|m| m.as_str().parse().unwrap()) })
}

pub fn slot_file(site: &str, n: Option<u32>) -> String {
    match n {
        None => format!("{site}.save"),
        Some(n) => format!("{site}.{n}.save"),
    }
}

/// `<site>.save` if absent, else the smallest n ≥ 2 with `<site>.<n>.save` absent.
pub fn lowest_free_slot(existing: &HashSet<String>, site: &str) -> String {
    let first = slot_file(site, None);
    if !existing.contains(&first) {
        return first;
    }
    (2..).map(|n| slot_file(site, Some(n))).find(|f| !existing.contains(f)).unwrap()
}

/// `flower_hill` → `Flower Hill`.
pub fn site_title(site: &str) -> String {
    site.split('_')
        .filter(|w| !w.is_empty())
        .map(|w| {
            let mut c = w.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupName {
    /// The slot file the backup was made from, e.g. `flower_hill.3.save`.
    pub slot: String,
    /// When the game set it aside (local time in the name, read as local time).
    pub set_aside: DateTime<Utc>,
}

/// `flower_hill.3-20261213-111928.save` → slot `flower_hill.3.save`.
pub fn parse_backup(file: &str) -> Option<BackupName> {
    let c = backup_re().captures(file)?;
    let slot = format!("{}.save", &c["slot"]);
    parse_slot(&slot)?;
    let naive = NaiveDateTime::parse_from_str(&format!("{}{}", &c["date"], &c["time"]), "%Y%m%d%H%M%S").ok()?;
    let set_aside = chrono::Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| Utc.from_utc_datetime(&naive));
    Some(BackupName { slot, set_aside })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_names() {
        assert_eq!(parse_slot("flower_hill.save"), Some(SlotName { site: "flower_hill".into(), n: None }));
        assert_eq!(parse_slot("flower_hill.7.save"), Some(SlotName { site: "flower_hill".into(), n: Some(7) }));
        assert_eq!(parse_slot("valley.12.save").unwrap().n, Some(12));
        assert!(parse_slot("valley.1.save").is_none());
        assert!(parse_slot("valley.01.save").is_none());
        assert!(parse_slot("steam_autocloud.vdf").is_none());
        assert!(parse_slot("Valley.save").is_none());
        assert_eq!(site_title("flower_hill"), "Flower Hill");
    }

    #[test]
    fn lowest_free_slot_follows_the_game() {
        let mut have: HashSet<String> = HashSet::new();
        assert_eq!(lowest_free_slot(&have, "flower_hill"), "flower_hill.save");
        have.insert("flower_hill.save".into());
        assert_eq!(lowest_free_slot(&have, "flower_hill"), "flower_hill.2.save");
        for f in ["flower_hill.2.save", "flower_hill.3.save", "flower_hill.7.save"] {
            have.insert(f.into());
        }
        assert_eq!(lowest_free_slot(&have, "flower_hill"), "flower_hill.4.save");
        // `.2`, `.3`, `.7` present but no plain slot: the plain slot is free first.
        have.remove("flower_hill.save");
        assert_eq!(lowest_free_slot(&have, "flower_hill"), "flower_hill.save");
    }

    #[test]
    fn backup_names() {
        let b = parse_backup("flower_hill.3-20261213-111928.save").unwrap();
        assert_eq!(b.slot, "flower_hill.3.save");
        assert_eq!(parse_backup("valley-20261213-002531.save").unwrap().slot, "valley.save");
        assert!(parse_backup("valley.save").is_none());
    }
}
