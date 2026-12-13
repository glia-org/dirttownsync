//! Sync rules that need no I/O (spec §6.2, §6.4, §6.5, §6.9, §6.10; amendments).

use crate::model::{ChoiceFile, ClaimFile, GameFacts, MemberFile, ModFact, VersionFile};
use crate::util::parse_time;
use chrono::{DateTime, Duration, Utc};
use dts_api::Difference;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub type Versions = BTreeMap<String, VersionFile>;

/// Versions no other version names as parent.
pub fn heads(versions: &Versions) -> Vec<String> {
    let parents: BTreeSet<&str> = versions.values().filter_map(|v| v.parent.as_deref()).collect();
    versions.keys().filter(|p| !parents.contains(p.as_str())).cloned().collect()
}

/// The version and all its ancestors still in the store.
pub fn lineage(versions: &Versions, path: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut cur = Some(path.to_string());
    while let Some(p) = cur {
        if !out.insert(p.clone()) {
            break;
        }
        cur = versions.get(&p).and_then(|v| v.parent.clone());
    }
    out
}

pub fn is_ancestor(versions: &Versions, ancestor: &str, of: &str) -> bool {
    lineage(versions, of).contains(ancestor)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Newest {
    pub main: Option<String>,
    /// All heads (one unless the world forked).
    pub heads: Vec<String>,
    /// Two or more heads and no choice covers them (two versions state).
    pub fork: bool,
}

fn by_tick<'a>(versions: &'a Versions, paths: &'a [String]) -> Option<&'a String> {
    paths.iter().max_by(|a, b| {
        let (va, vb) = (&versions[*a], &versions[*b]);
        va.tick
            .cmp(&vb.tick)
            .then_with(|| va.uploaded_at.cmp(&vb.uploaded_at))
            .then_with(|| vb.device.cmp(&va.device))
    })
}

/// Main head: the head a covering choice leaves, else the highest tick (spec §6.2).
///
/// A choice covers the current heads when all but one of them continue a head the choice put
/// aside (`others`); the one left is the main head. This keeps a choice in force after the
/// chosen line is played on.
pub fn newest(versions: &Versions, choices: &[ChoiceFile]) -> Newest {
    let hs = heads(versions);
    if hs.len() <= 1 {
        return Newest { main: hs.first().cloned(), heads: hs, fork: false };
    }
    let mut sorted: Vec<&ChoiceFile> = choices.iter().collect();
    sorted.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.device.cmp(&b.device)));
    for c in sorted {
        let others: BTreeSet<&str> = c.others.iter().map(|s| s.as_str()).collect();
        let left: Vec<String> = hs.iter().filter(|h| !lineage(versions, h).iter().any(|p| others.contains(p.as_str()))).cloned().collect();
        if left.len() == 1 {
            return Newest { main: Some(left[0].clone()), heads: hs, fork: false };
        }
    }
    Newest { main: by_tick(versions, &hs).cloned(), heads: hs, fork: true }
}

/// Versions to delete: beyond the newest `keep` by `uploaded_at`, never a head, never one
/// named by the newest choice; then blobs no remaining version names.
pub fn prune(versions: &Versions, choices: &[ChoiceFile], blobs: &BTreeSet<String>, keep: usize) -> (Vec<String>, Vec<String>) {
    let hs: BTreeSet<String> = heads(versions).into_iter().collect();
    let mut protected = hs.clone();
    if let Some(c) = choices.iter().max_by(|a, b| a.at.cmp(&b.at)) {
        protected.insert(c.chosen.clone());
        protected.extend(c.others.iter().cloned());
    }
    let mut order: Vec<(&String, &VersionFile)> = versions.iter().collect();
    order.sort_by(|a, b| b.1.uploaded_at.cmp(&a.1.uploaded_at).then_with(|| a.0.cmp(b.0)));
    let drop: Vec<String> = order.iter().skip(keep).filter(|(p, _)| !protected.contains(*p)).map(|(p, _)| (*p).clone()).collect();
    let used: BTreeSet<&str> = versions.iter().filter(|(p, _)| !drop.contains(p)).map(|(_, v)| v.sha256.as_str()).collect();
    let blobs_drop = blobs.iter().filter(|b| !used.contains(b.as_str())).cloned().collect();
    (drop, blobs_drop)
}

// ---------------------------------------------------------------- claims

#[derive(Debug, Clone)]
pub struct SeenClaim {
    pub claim: ClaimFile,
    /// By the storage's clock.
    pub written_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Holder {
    pub device: String,
    pub since: String,
    pub renewed: DateTime<Utc>,
    pub stale: bool,
}

/// Who holds the world, judged by the storage's clock (amendments: clocks): claims written
/// less than `lapse` ago are valid; the earliest `since` wins, except that a take-over beats
/// the claim it took over; a holder silent for more than `stale` stopped responding.
pub fn holder(claims: &[SeenClaim], world: &str, store_now: DateTime<Utc>, stale: Duration, lapse: Duration) -> Option<Holder> {
    let valid: Vec<&SeenClaim> =
        claims.iter().filter(|c| c.claim.world.as_deref() == Some(world) && store_now - c.written_at < lapse).collect();
    let beaten: Vec<(&str, &str)> =
        valid.iter().filter_map(|c| c.claim.taken_over_from.as_deref().map(|from| (from, c.claim.since.as_str()))).collect();
    let winner = valid
        .iter()
        .filter(|c| !beaten.iter().any(|(from, since)| *from == c.claim.device && c.claim.since.as_str() <= *since))
        .min_by(|a, b| {
            let ta = parse_time(&a.claim.since);
            let tb = parse_time(&b.claim.since);
            ta.cmp(&tb).then_with(|| a.claim.device.cmp(&b.claim.device))
        })?;
    Some(Holder {
        device: winner.claim.device.clone(),
        since: winner.claim.since.clone(),
        renewed: winner.written_at,
        stale: store_now - winner.written_at > stale,
    })
}

// ---------------------------------------------------------------- readiness and differences

/// Compares `0.2.0`-style versions numerically.
pub fn cmp_version(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |s: &str| s.split('.').map(|p| p.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parse(a).cmp(&parse(b))
}

/// Difference lines for the crew (spec §6.9 with the amendments' reference rules): game update
/// waiting; a game version older than the newest any member has; mods compared with what most
/// members have (ties broken by this PC).
pub fn differences(members: &[&MemberFile], me: &str) -> Vec<Difference> {
    let mut waiting = Vec::new();
    let mut older = Vec::new();
    let mut missing = Vec::new();
    let mut other = Vec::new();
    let newest = members.iter().filter_map(|m| m.game.version.as_deref()).max_by(|a, b| cmp_version(a, b)).map(|s| s.to_string());
    for m in members {
        if let (Some(a), Some(b)) = (m.game.steam_build, m.game.steam_target_build) {
            if a != b && b != 0 {
                waiting.push(Difference::UpdateWaiting { device: m.device.clone(), name: m.name.clone() });
            }
        }
        if let (Some(has), Some(needs)) = (m.game.version.as_deref(), newest.as_deref()) {
            if cmp_version(has, needs).is_lt() {
                older.push(Difference::OlderGame { device: m.device.clone(), name: m.name.clone(), has: has.into(), needs: needs.into() });
            }
        }
    }
    let n = members.len();
    let mine: Option<&MemberFile> = members.iter().find(|m| m.device == me).copied();
    let mut ids: BTreeMap<&str, Vec<&ModFact>> = BTreeMap::new();
    for m in members {
        for f in &m.mods {
            ids.entry(f.id.as_str()).or_default().push(f);
        }
    }
    for (id, have) in ids {
        let i_have = mine.and_then(|m| m.mods.iter().find(|f| f.id == id));
        let in_reference = have.len() * 2 > n || (have.len() * 2 == n && i_have.is_some());
        if !in_reference {
            continue;
        }
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for f in &have {
            *counts.entry(f.fingerprint.as_str()).or_default() += 1;
        }
        let best = counts.values().copied().max().unwrap_or(0);
        let mut tied: Vec<&str> = counts.iter().filter(|(_, c)| **c == best).map(|(f, _)| *f).collect();
        tied.sort();
        let reference = i_have.map(|f| f.fingerprint.as_str()).filter(|f| tied.contains(f)).unwrap_or(tied[0]).to_string();
        let name = have.iter().find(|f| !f.name.is_empty()).map(|f| f.name.clone()).unwrap_or_else(|| id.to_string());
        let item = have.iter().find_map(|f| f.workshop_item);
        for m in members {
            match m.mods.iter().find(|f| f.id == id) {
                None => missing.push(Difference::MissingMod { device: m.device.clone(), name: m.name.clone(), mod_name: name.clone(), workshop_item: item }),
                Some(f) if f.fingerprint != reference => other.push(Difference::OtherModVersion {
                    device: m.device.clone(),
                    name: m.name.clone(),
                    mod_name: name.clone(),
                    workshop_item: item,
                }),
                _ => {}
            }
        }
    }
    waiting.into_iter().chain(older).chain(missing).chain(other).collect()
}

/// Problems this PC has with a world's main head (spec §6.10). The lines name the player who
/// saved that version.
pub fn warnings(head: &VersionFile, my_game: &GameFacts, my_mods: &[ModFact]) -> Vec<Difference> {
    let mut out = Vec::new();
    let (device, name) = (head.device.clone(), head.player.clone());
    let older = match (my_game.steam_build, head.game.steam_build) {
        (Some(mine), Some(theirs)) => mine < theirs,
        _ => match (my_game.version.as_deref(), head.game.version.as_deref()) {
            (Some(mine), Some(theirs)) => cmp_version(mine, theirs).is_lt(),
            _ => false,
        },
    };
    if older {
        out.push(Difference::OlderGame {
            device: device.clone(),
            name: name.clone(),
            has: my_game.version.clone().unwrap_or_default(),
            needs: head.game.version.clone().unwrap_or_default(),
        });
    }
    for m in &head.mods {
        let mod_name = if m.name.is_empty() { m.id.clone() } else { m.name.clone() };
        match my_mods.iter().find(|f| f.id == m.id) {
            None => out.push(Difference::MissingMod { device: device.clone(), name: name.clone(), mod_name, workshop_item: m.workshop_item }),
            Some(f) if f.fingerprint != m.fingerprint => {
                out.push(Difference::OtherModVersion { device: device.clone(), name: name.clone(), mod_name, workshop_item: m.workshop_item })
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(parent: Option<&str>, tick: u64, device: &str, at: &str) -> VersionFile {
        VersionFile {
            world: "W".into(),
            parent: parent.map(|s| s.into()),
            sha256: format!("{device}{tick}"),
            size: 1,
            tick,
            format: 39,
            game: GameFacts::default(),
            mods: vec![],
            device: device.into(),
            player: device.into(),
            with: None,
            uploaded_at: at.into(),
            hosted: false,
        }
    }

    #[test]
    fn heads_fork_and_choice() {
        let mut vs = Versions::new();
        vs.insert("a".into(), v(None, 10, "A", "2026-12-13T10:00:00Z"));
        vs.insert("b".into(), v(Some("a"), 20, "B", "2026-12-13T11:00:00Z"));
        assert_eq!(newest(&vs, &[]), Newest { main: Some("b".into()), heads: vec!["b".into()], fork: false });
        vs.insert("c".into(), v(Some("a"), 30, "C", "2026-12-13T11:05:00Z"));
        let n = newest(&vs, &[]);
        assert!(n.fork);
        assert_eq!(n.main.as_deref(), Some("c"));
        let choice = ChoiceFile { chosen: "b".into(), others: vec!["c".into()], device: "A".into(), at: "2026-12-13T12:00:00Z".into() };
        let n = newest(&vs, std::slice::from_ref(&choice));
        assert_eq!((n.main.as_deref(), n.fork), (Some("b"), false));
        // Playing on from the chosen version keeps the choice in force.
        vs.insert("d".into(), v(Some("b"), 40, "B", "2026-12-13T13:00:00Z"));
        let n = newest(&vs, std::slice::from_ref(&choice));
        assert_eq!((n.main.as_deref(), n.fork), (Some("d"), false));
    }

    #[test]
    fn pruning_keeps_heads_and_choice() {
        let mut vs = Versions::new();
        let mut prev: Option<String> = None;
        for i in 0..8u64 {
            let p = format!("v{i}");
            vs.insert(p.clone(), v(prev.as_deref(), i, "A", &format!("2026-12-13T10:0{i}:00Z")));
            prev = Some(p);
        }
        let blobs: BTreeSet<String> = vs.values().map(|v| v.sha256.clone()).chain(["stray".to_string()]).collect();
        let choice = ChoiceFile { chosen: "v1".into(), others: vec![], device: "A".into(), at: "x".into() };
        let (drop, drop_blobs) = prune(&vs, &[choice], &blobs, 5);
        assert_eq!(drop, vec!["v2".to_string(), "v0".to_string()]);
        assert!(drop_blobs.contains(&"stray".to_string()));
        assert!(drop_blobs.contains(&"A0".to_string()));
        assert!(!drop_blobs.contains(&"A1".to_string()));
    }

    #[test]
    fn claims_by_storage_clock() {
        let t = |s: &str| parse_time(s).unwrap();
        let claim = |d: &str, since: &str, from: Option<&str>, written: &str| SeenClaim {
            claim: ClaimFile { device: d.into(), world: Some("W".into()), since: since.into(), renewed_at: since.into(), taken_over_from: from.map(|s| s.into()) },
            written_at: t(written),
        };
        let (stale, lapse) = (Duration::minutes(2), Duration::minutes(10));
        let a = claim("A", "2026-12-13T10:00:00Z", None, "2026-12-13T10:09:00Z");
        let b = claim("B", "2026-12-13T10:05:00Z", None, "2026-12-13T10:09:30Z");
        let h = holder(&[a.clone(), b.clone()], "W", t("2026-12-13T10:10:00Z"), stale, lapse).unwrap();
        assert_eq!((h.device.as_str(), h.stale), ("A", false));
        let h = holder(&[a.clone(), b.clone()], "W", t("2026-12-13T10:11:30Z"), stale, lapse).unwrap();
        assert_eq!((h.device.as_str(), h.stale), ("A", true));
        // A lapses after 10 min of storage time; B is left.
        let h = holder(&[a.clone(), b.clone()], "W", t("2026-12-13T10:19:10Z"), stale, lapse).unwrap();
        assert_eq!(h.device, "B");
        // A take-over beats the claim it took over.
        let c = claim("C", "2026-12-13T10:12:00Z", Some("A"), "2026-12-13T10:12:00Z");
        let h = holder(&[a, c], "W", t("2026-12-13T10:12:30Z"), stale, lapse).unwrap();
        assert_eq!(h.device, "C");
    }

    fn member(d: &str, version: &str, mods: &[(&str, &str)]) -> MemberFile {
        MemberFile {
            device: d.into(),
            name: d.into(),
            app_version: "0.1.0".into(),
            platform: "windows".into(),
            last_seen: "x".into(),
            game: GameFacts { version: Some(version.into()), steam_build: Some(1), steam_target_build: Some(1), ..Default::default() },
            mods: mods
                .iter()
                .map(|(id, fp)| ModFact { id: (*id).into(), name: (*id).into(), fingerprint: (*fp).into(), workshop_item: Some(9), workshop_updated: None })
                .collect(),
            lobby: None,
        }
    }

    #[test]
    fn crew_differences() {
        let a = member("A", "0.2.0", &[("road", "1"), ("dig", "x")]);
        let b = member("B", "0.2.0", &[("road", "2")]);
        let c = member("C", "0.1.9", &[("road", "1")]);
        let d = differences(&[&a, &b, &c], "A");
        assert_eq!(d.len(), 2, "{d:?}");
        assert!(matches!(&d[0], Difference::OlderGame { device, needs, .. } if device == "C" && needs == "0.2.0"));
        assert!(matches!(&d[1], Difference::OtherModVersion { device, .. } if device == "B"));
        // Tie on `dig` (1 of 2): this PC has it, so the other lacks it.
        let d = differences(&[&a, &b], "A");
        assert!(d.iter().any(|x| matches!(x, Difference::MissingMod { device, mod_name, .. } if device == "B" && mod_name == "dig")));
        let mut w = member("W", "0.2.0", &[]);
        w.game.steam_target_build = Some(2);
        assert!(matches!(differences(&[&w], "W")[0], Difference::UpdateWaiting { .. }));
        assert!(differences(&[&a], "A").is_empty());
    }
}
