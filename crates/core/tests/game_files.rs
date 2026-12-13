//! Game reader against samples of real files (first 4 KB of saves, a short log excerpt) and a
//! read-only look at the real game folder when this PC has one.

use dts_core::game::header::{parse_header, read_header};
use dts_core::game::log::{parse_line, LogEvent, Session};
use dts_core::game::slots::{parse_backup, parse_slot};
use std::path::{Path, PathBuf};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures").join(name)
}

#[test]
fn real_save_headers() {
    let h = read_header(&fixture("flower_hill.3.head.save")).unwrap();
    assert_eq!(h.format, 39);
    assert_eq!(h.ground_stamp, "942d5fd492f3e0f0");
    assert_eq!(h.recipe, "sites/flower_hill/flower_hill.toml");
    assert_eq!(h.tick, 5029); // matches the log's `save: wrote … flower_hill.3.save at tick 5029`
    let v = read_header(&fixture("valley.head.save")).unwrap();
    assert_eq!((v.recipe.as_str(), v.tick, v.ground_stamp.as_str()), ("sites/valley/valley.toml", 27860, "607c5fdca7ef3a9c"));
    let b = read_header(&fixture("flower_hill-20261213-112407.head.save")).unwrap();
    assert_eq!(b.tick, 295837); // the log's `save: loaded at tick 295837 … flower_hill.save`
    assert!(parse_header(b"DIGSAVEX").is_none());
}

#[test]
fn real_log_excerpt() {
    let text = std::fs::read_to_string(fixture("dirttown.excerpt.log")).unwrap();
    let events: Vec<LogEvent> = text.lines().filter_map(parse_line).collect();
    let mut s = Session::default();
    let mut seen_open = None;
    for e in &events {
        s.apply(e);
        if let LogEvent::Loaded { .. } = e {
            seen_open = s.open_slot.clone();
            assert!(s.hosting, "hosting comes before the load");
        }
    }
    assert_eq!(s.version.as_deref(), Some("0.2.0"));
    assert_eq!(s.build.as_deref(), Some("5c25db8fe242"));
    assert_eq!(s.data_stamp.as_deref(), Some("84379b9ca23f615b"));
    assert_eq!(s.lobby.as_deref(), Some("109775243000000042"));
    assert_eq!(seen_open.as_deref(), Some("valley.save"));
    assert!(events.contains(&LogEvent::Wrote { slot: "valley.save".into(), tick: 27860 }));
    assert_eq!(s.open_slot, None);
    assert!(s.in_main_menu);
    assert_eq!(s.last_loaded.as_deref(), Some("valley.save"));
}

/// Read only: never writes into the game folder.
#[test]
fn smoke_real_game_folder() {
    let Some(dir) = std::env::var_os("DTS_REAL_GAME_DIR").map(PathBuf::from) else {
        eprintln!("DTS_REAL_GAME_DIR not set; skipped");
        return;
    };
    if !dir.join("saves").is_dir() {
        eprintln!("no real game folder here; skipped");
        return;
    }
    let mut slots = Vec::new();
    for e in std::fs::read_dir(dir.join("saves")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(s) = parse_slot(&name) {
            let h = read_header(&e.path()).expect("every slot is a save");
            assert!(h.recipe.contains(&s.site), "{name}: {}", h.recipe);
            slots.push((name, h.tick));
        }
    }
    assert!(slots.iter().any(|(n, _)| n == "flower_hill.save"));
    assert!(slots.iter().any(|(n, _)| n == "valley.save"));
    let mut backups = 0;
    for e in std::fs::read_dir(dir.join("backup")).unwrap().flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        if let Some(b) = parse_backup(&name) {
            assert!(parse_slot(&b.slot).is_some());
            assert!(read_header(&e.path()).is_some());
            backups += 1;
        }
    }
    eprintln!("real folder: {slots:?}, {backups} backups");
    assert!(backups > 0);
}
