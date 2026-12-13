//! The engine on the owner's real game folder, read only (no crew, no restore: nothing is
//! written there). Runs only when DTS_REAL_GAME_DIR names a game account folder.

use dts_api::{AppState, Backend, EventSink, Language, Notice, Progress};
use dts_core::{builtin_connectors, Engine, EngineConfig, Secrets, Timings};
use std::path::PathBuf;
use std::sync::Arc;

struct Quiet;
impl EventSink for Quiet {
    fn state(&self, _: &AppState) {}
    fn notice(&self, _: &Notice) {}
    fn progress(&self, _: &Progress) {}
}

#[tokio::test]
async fn lists_real_worlds_read_only() {
    let Some(game) = std::env::var_os("DTS_REAL_GAME_DIR").map(PathBuf::from) else {
        eprintln!("DTS_REAL_GAME_DIR not set; skipped");
        return;
    };
    let account = game.file_name().unwrap().to_string_lossy().to_string();
    if !game.join("saves").is_dir() {
        eprintln!("no real game folder here; skipped");
        return;
    }
    let before: Vec<(String, u64, std::time::SystemTime)> = std::fs::read_dir(game.join("saves"))
        .unwrap()
        .flatten()
        .map(|e| {
            let m = e.metadata().unwrap();
            (e.file_name().to_string_lossy().to_string(), m.len(), m.modified().unwrap())
        })
        .collect();
    let data = tempfile::tempdir().unwrap();
    let cfg = EngineConfig {
        data_dir: data.path().to_path_buf(),
        game_dir: Some(game.clone()),
        log_file: None,
        steam_dir: dts_core::game::steam::steam_dir(),
        secrets: Secrets::File(data.path().join("secrets.json")),
        timings: Timings::default(),
        app_version: "test".into(),
        platform: "windows".into(),
        game_running: Some(Arc::new(|| false)),
        system_language: Some(Language::En),
    };
    let e = Engine::new(cfg, builtin_connectors(), Arc::new(Quiet)).await.unwrap();
    e.step().await;
    let s = e.get_state().await;
    assert!(s.game.found);
    assert_eq!(s.game.account_id.as_deref(), Some(account.as_str()));
    assert_eq!(s.game.language, Some(Language::De));
    assert!(s.game.steam_build.is_some());
    assert_ne!(s.me, account, "Steam name read from loginusers.vdf");
    let slots: Vec<&String> = before.iter().map(|(n, _, _)| n).filter(|n| n.ends_with(".save")).collect();
    assert_eq!(s.worlds.len(), slots.len());
    for w in &s.worlds {
        let slot = w.slot.as_ref().unwrap();
        let h = dts_core::game::header::read_header(&game.join("saves").join(slot)).unwrap();
        assert_eq!(w.play_ticks, h.tick as u64, "{slot}");
        assert!(slot.starts_with(&w.site));
        assert!(w.name_is_suggested);
        assert!(w.game_row.is_some());
        let backups = std::fs::read_dir(game.join("backup"))
            .unwrap()
            .flatten()
            .filter(|b| dts_core::game::slots::parse_backup(&b.file_name().to_string_lossy()).is_some_and(|x| x.slot == *slot))
            .count();
        let listed = w.versions.iter().filter(|v| v.id.starts_with("backup:")).count();
        // Backups with the same bytes as the current save are listed once, as the current one.
        assert!(listed <= backups && listed + 1 >= backups, "{slot}: {listed} of {backups}");
        eprintln!("{} | {} | {:?} | {} versions", w.name, slot, w.game_row.as_ref().map(|r| (&r.saved, &r.size, &r.play)), w.versions.len());
    }
    let after: Vec<(String, u64, std::time::SystemTime)> = std::fs::read_dir(game.join("saves"))
        .unwrap()
        .flatten()
        .map(|e| {
            let m = e.metadata().unwrap();
            (e.file_name().to_string_lossy().to_string(), m.len(), m.modified().unwrap())
        })
        .collect();
    assert_eq!(before, after, "nothing changed in the real saves folder");
}
