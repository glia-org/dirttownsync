//! Simulations with two and three engines (each with its own data folder and fake game
//! folder) on one folder crew in a temp folder. Timings are shortened: a claim stops
//! responding after 1 s of storage time instead of 2 min.

use async_trait::async_trait;
use dts_api::{
    ActionError, AppState, Backend, Connected, Connector, CrewAddress, CrewStore, Entry, EventSink, FileLimit, JoinPreview, Language, Notice, NoticeKind, Progress,
    SendProblem, Store, StoreError, StoreKind, StoreUsage, WorldState, WorldUse,
};
use dts_core::game::header::make_save;
use dts_core::{builtin_connectors, Engine, EngineConfig, Secrets, Timings};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Rec {
    notices: Mutex<Vec<Notice>>,
}
impl EventSink for Rec {
    fn state(&self, _: &AppState) {}
    fn notice(&self, n: &Notice) {
        self.notices.lock().unwrap().push(n.clone());
    }
    fn progress(&self, _: &Progress) {}
}

struct Dev {
    _dir: tempfile::TempDir,
    e: Arc<Engine>,
    running: Arc<AtomicBool>,
    saves: PathBuf,
    backups: PathBuf,
    log: PathBuf,
    steam: PathBuf,
    sink: Arc<Rec>,
}

const FLOWER: &str = "sites/flower_hill/flower_hill.toml";
const STAMP: [u8; 8] = [0x94, 0x2d, 0x5f, 0xd4, 0x92, 0xf3, 0xe0, 0xf0];

fn timings() -> Timings {
    Timings {
        watch: Duration::from_millis(50),
        poll: Duration::from_secs(3600),
        poll_active: Duration::from_secs(3600),
        renew: Duration::ZERO,
        stale: Duration::from_millis(1000),
        lapse: Duration::from_secs(8),
        member_every: Duration::ZERO,
        settle: Duration::ZERO,
        online: Duration::from_secs(600),
        gone: Duration::from_millis(300),
        upgrade_retry: Duration::from_secs(3600),
        storage_every: Duration::ZERO,
        send_retry: Duration::from_secs(3600),
        send_retry_long: Duration::from_secs(3600),
    }
}

async fn dev(name: &str, account: &str) -> Dev {
    dev_with(name, account, timings()).await
}

async fn dev_with(name: &str, account: &str, timings: Timings) -> Dev {
    dev_full(name, account, timings, builtin_connectors(), false).await
}

/// `bare`: this PC knows neither its Steam build nor its game version.
async fn dev_full(name: &str, account: &str, timings: Timings, connectors: Vec<Arc<dyn Connector>>, bare: bool) -> Dev {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("Dirt Town");
    let acc = root.join(account);
    std::fs::create_dir_all(acc.join("saves")).unwrap();
    std::fs::create_dir_all(acc.join("backup")).unwrap();
    std::fs::write(acc.join("settings.machine.toml"), "language = \"de\"\n").unwrap();
    let log = root.join("dirttown.log");
    let log_text = if bare { "main menu\n" } else { "data: packed x\nDirt Town 0.2.0 (5c25db8fe242), data x\nmain menu\n" };
    std::fs::write(&log, log_text).unwrap();
    let steam = dir.path().join("Steam");
    std::fs::create_dir_all(steam.join("config")).unwrap();
    std::fs::create_dir_all(steam.join("steamapps")).unwrap();
    let id64 = 76561197960265728u64 + account.parse::<u64>().unwrap();
    std::fs::write(
        steam.join("config/loginusers.vdf"),
        format!("\"users\"\n{{\n\t\"{id64}\"\n\t{{\n\t\t\"PersonaName\"\t\t\"{name}\"\n\t}}\n}}\n"),
    )
    .unwrap();
    std::fs::write(steam.join("steamapps/appmanifest_5275590.acf"), "\"AppState\"\n{\n\t\"buildid\"\t\t\"27290801\"\n\t\"TargetBuildID\"\t\t\"27290801\"\n}\n").unwrap();
    let running = Arc::new(AtomicBool::new(false));
    let r = running.clone();
    let data = dir.path().join("data");
    let cfg = EngineConfig {
        secrets: Secrets::File(data.join("secrets.json")),
        data_dir: data,
        game_dir: Some(acc.clone()),
        log_file: None,
        steam_dir: if bare { None } else { Some(steam.clone()) },
        timings,
        app_version: "test".into(),
        platform: "windows".into(),
        game_running: Some(Arc::new(move || r.load(Ordering::SeqCst))),
        system_language: Some(Language::En),
    };
    let sink = Arc::new(Rec::default());
    let e = Engine::new(cfg, connectors, sink.clone()).await.unwrap();
    Dev { saves: acc.join("saves"), backups: acc.join("backup"), log, steam, _dir: dir, e, running, sink }
}

impl Dev {
    fn manifest(&self, build: u64, target: u64) {
        let text = format!("\"AppState\"\n{{\n\t\"buildid\"\t\t\"{build}\"\n\t\"TargetBuildID\"\t\t\"{target}\"\n}}\n");
        std::fs::write(self.steam.join("steamapps/appmanifest_5275590.acf"), text).unwrap();
    }
    fn save(&self, file: &str, tick: u32, body: &str) -> Vec<u8> {
        let b = make_save(FLOWER, STAMP, tick, body.as_bytes());
        std::fs::write(self.saves.join(file), &b).unwrap();
        b
    }
    fn read(&self, file: &str) -> Option<Vec<u8>> {
        std::fs::read(self.saves.join(file)).ok()
    }
    fn log(&self, line: &str) {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&self.log).unwrap();
        writeln!(f, "{line}").unwrap();
    }
    fn load(&self, slot: &str, tick: u32) {
        self.running.store(true, Ordering::SeqCst);
        self.log("net: hosting on Steam as 76561197960265729");
        self.log(&format!(r"save: loaded at tick {tick}, 14 of 14 record(s), on foot, from C:\Users\X\AppData\Roaming\Dirt Town\1/saves/{slot}"));
    }
    fn play(&self, slot: &str, tick: u32, body: &str) -> Vec<u8> {
        let b = self.save(slot, tick, body);
        self.log(&format!(r"save: wrote C:\Users\X\AppData\Roaming\Dirt Town\1/saves/{slot} at tick {tick}, 14 machine(s), 0.62 MB"));
        b
    }
    fn quit(&self) {
        self.log("net: left the session, 0.00 s to send what was queued");
        self.log("main menu");
        self.running.store(false, Ordering::SeqCst);
    }
    async fn sync(&self) {
        self.e.step().await;
        self.e.catch_up().await;
    }
    async fn state(&self) -> AppState {
        self.e.get_state().await
    }
    async fn world(&self, world: &str) -> dts_api::WorldView {
        self.state().await.worlds.into_iter().find(|w| w.world == world).unwrap_or_else(|| panic!("no world {world}"))
    }
    async fn only_world(&self) -> String {
        let s = self.state().await;
        assert_eq!(s.worlds.len(), 1, "{:?}", s.worlds.iter().map(|w| &w.slot).collect::<Vec<_>>());
        s.worlds[0].world.clone()
    }
}

fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| (e.file_name().to_string_lossy().to_string(), std::fs::read(e.path()).unwrap()))
        .collect();
    v.sort();
    v
}

/// A shares its world with B: crew made, joined, first version uploaded and placed on B.
async fn crew_of_two() -> (tempfile::TempDir, Dev, Dev, String, String) {
    let a = dev("Anna", "1001").await;
    let b = dev("Ben", "1002").await;
    crew_of(a, b, 39).await
}

/// Sets the save format of an existing file (the game writes a newer one after an update).
fn set_format(path: &Path, format: u32) {
    let mut b = std::fs::read(path).unwrap();
    b[8..12].copy_from_slice(&format.to_le_bytes());
    std::fs::write(path, b).unwrap();
}

/// `crew_of_two` for given engines; A's world is saved with `format`.
async fn crew_of(a: Dev, b: Dev, format: u32) -> (tempfile::TempDir, Dev, Dev, String, String) {
    let store = tempfile::tempdir().unwrap();
    a.save("flower_hill.save", 1000, "anna-1");
    set_format(&a.saves.join("flower_hill.save"), format);
    b.save("flower_hill.save", 50, "ben-own");
    a.sync().await;
    b.sync().await;
    let link = a.e.create_crew_folder("Sunday Diggers", &store.path().to_string_lossy()).await.unwrap();
    assert!(link.starts_with("dirttown-sync://join/folder?path="));
    let preview = b.e.preview_join(&link).await.unwrap();
    assert_eq!(preview.crew_name, "Sunday Diggers");
    b.e.join_crew(&link).await.unwrap();
    let crew = a.state().await.crews[0].crew.clone();
    let w = a.only_world().await;
    a.e.share_world(&w, &crew).await.unwrap();
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate));
    b.sync().await;
    (store, a, b, crew, w)
}

#[tokio::test(flavor = "multi_thread")]
async fn share_places_the_world_on_the_other_pc() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    // B's own Flower Hill save stays; A's world arrives in the lowest free slot.
    assert_eq!(b.read("flower_hill.2.save"), a.read("flower_hill.save"));
    assert!(b.read("flower_hill.save").unwrap().ends_with(b"ben-own"));
    let bw = b.world(&w).await;
    assert!(matches!(bw.state, WorldState::UpToDate), "{:?}", bw.state);
    assert_eq!(bw.slot.as_deref(), Some("flower_hill.2.save"));
    assert!(bw.shared);
    assert_eq!(bw.name, a.world(&w).await.name);
    assert_eq!(bw.game_row.as_ref().unwrap().saved, "GERADE EBEN", "game words in the game's language");
    assert!(b.sink.notices.lock().unwrap().iter().any(|n| matches!(&n.kind, NoticeKind::WorldArrived { world, from } if *world == w && from == "Anna")));
    // Crew view: both members, A manages and sees the link, B does not.
    a.sync().await;
    let ac = &a.state().await.crews[0];
    assert!(ac.me_manager && ac.invite_link.is_some());
    assert_eq!(ac.members.len(), 2);
    let bc = &b.state().await.crews[0];
    assert!(!bc.me_manager && bc.invite_link.is_none());
    assert!(bc.differences.is_empty());
    // Renaming travels.
    a.e.rename_world(&w, "Sand pit").await.unwrap();
    b.sync().await;
    assert_eq!(b.world(&w).await.name, "Sand pit");
}

#[tokio::test(flavor = "multi_thread")]
async fn newer_version_waits_while_the_game_has_the_world_open() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    // B plays the world: A sees the claim.
    b.load("flower_hill.2.save", 1000);
    b.sync().await;
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Ben"));
    assert!(matches!(b.world(&w).await.state, WorldState::YouArePlaying));
    let ben2 = b.play("flower_hill.2.save", 2000, "ben-2");
    b.quit();
    b.sync().await;
    // A has the game open on this world (its own, game-made slot): the new version waits.
    let anna1 = a.read("flower_hill.save").unwrap();
    a.load("flower_hill.save", 1000);
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::WaitingForGame { ref from } if from == "Ben"), "{:?}", a.world(&w).await.state);
    assert_eq!(a.read("flower_hill.2.save"), None);
    // Back in the main menu: a new slot is safe; the game's own slot is never overwritten.
    a.log("net: left the session");
    a.log("main menu");
    a.e.step().await;
    assert_eq!(a.read("flower_hill.2.save").unwrap(), ben2);
    assert_eq!(a.read("flower_hill.save").unwrap(), anna1);
    let aw = a.world(&w).await;
    assert_eq!(aw.slot.as_deref(), Some("flower_hill.2.save"));
    assert!(matches!(aw.state, WorldState::UpToDate), "{:?}", aw.state);
    assert_eq!(a.state().await.worlds.len(), 1, "the superseded slot is no new world");
    // Next version: A has the app's slot open; it waits, then lands in the same slot when the game closes.
    b.load("flower_hill.2.save", 2000);
    let ben3 = b.play("flower_hill.2.save", 3000, "ben-3");
    b.quit();
    b.sync().await;
    a.load("flower_hill.2.save", 2000);
    a.sync().await;
    assert_eq!(a.read("flower_hill.2.save").unwrap(), ben2);
    a.quit();
    a.e.step().await;
    assert_eq!(a.read("flower_hill.2.save").unwrap(), ben3);
    assert_eq!(a.read("flower_hill.3.save"), None);
}

#[tokio::test(flavor = "multi_thread")]
async fn stopped_responding_and_take_over_with_three_pcs() {
    let (store, a, b, _crew, w) = crew_of_two().await;
    let c = dev("Chris", "1003").await;
    c.save("flower_hill.save", 10, "chris-own");
    c.sync().await;
    let link = a.state().await.crews[0].invite_link.clone().unwrap();
    c.e.join_crew(&link).await.unwrap();
    assert_eq!(c.read("flower_hill.2.save"), a.read("flower_hill.save"));
    // B opens the world and then goes silent (no more renewals).
    b.load("flower_hill.2.save", 1000);
    b.e.step().await;
    c.sync().await;
    assert!(matches!(c.world(&w).await.state, WorldState::Playing { ref device, .. } if *device == b.e.device().await));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    c.sync().await;
    let st = c.world(&w).await.state;
    assert!(matches!(st, WorldState::StoppedResponding { ref name, .. } if name == "Ben"), "{st:?}");
    // C takes over: A sees C playing; B, back again, sees that C took over.
    c.e.take_over(&w).await.unwrap();
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Chris"), "{:?}", a.world(&w).await.state);
    b.sync().await;
    assert!(matches!(b.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Chris"), "{:?}", b.world(&w).await.state);
    // Taking over a claim that is fresh is refused.
    assert!(a.e.take_over(&w).await.is_err());
    drop(store);
}

#[tokio::test(flavor = "multi_thread")]
async fn parallel_play_forks_and_choose_version_settles_it() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    // Both play the same version at the same time.
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    let ben2 = b.play("flower_hill.2.save", 2100, "ben-2");
    a.e.step().await;
    b.e.step().await;
    a.e.catch_up().await;
    b.e.catch_up().await;
    let aw = a.world(&w).await;
    assert!(matches!(aw.state, WorldState::TwoVersions), "{:?}", aw.state);
    assert!(matches!(b.world(&w).await.state, WorldState::TwoVersions));
    let fork = aw.fork.unwrap();
    assert_eq!(fork.heads.len(), 2);
    let bens = fork.heads.iter().find(|h| h.by == "Ben").unwrap().id.clone();
    // Nothing was placed during the fork.
    assert_eq!(a.read("flower_hill.save").unwrap(), anna2);
    a.e.choose_version(&w, &bens).await.unwrap();
    let aw = a.world(&w).await;
    assert!(matches!(aw.state, WorldState::UpToDate), "{:?}", aw.state);
    // A's own play stays in its slot; Ben's version goes into a new one.
    assert_eq!(a.read("flower_hill.save").unwrap(), anna2);
    assert_eq!(a.read("flower_hill.2.save").unwrap(), ben2);
    assert_eq!(aw.slot.as_deref(), Some("flower_hill.2.save"));
    b.sync().await;
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate));
    assert_eq!(b.read("flower_hill.2.save").unwrap(), ben2);
    // Playing on from the chosen version is no new fork.
    let ben3 = b.play("flower_hill.2.save", 3000, "ben-3");
    b.sync().await;
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate));
    assert_eq!(a.read("flower_hill.2.save").unwrap(), ben3);
}

#[tokio::test(flavor = "multi_thread")]
async fn restore_makes_a_new_slot_and_overwrites_nothing() {
    let a = dev("Anna", "1001").await;
    for (f, t) in [("flower_hill.save", 10), ("flower_hill.2.save", 20), ("flower_hill.3.save", 30), ("flower_hill.7.save", 70)] {
        a.save(f, t, f);
    }
    let old = make_save(FLOWER, STAMP, 5, b"older");
    std::fs::write(a.backups.join("flower_hill.3-20261213-111928.save"), &old).unwrap();
    a.sync().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 4);
    let w3 = s.worlds.iter().find(|w| w.slot.as_deref() == Some("flower_hill.3.save")).unwrap();
    let backup = w3.versions.iter().find(|v| v.id.starts_with("backup:")).expect("backup listed as a version").clone();
    assert_eq!(backup.play_ticks, 5);
    assert!(w3.versions[0].current);
    let saves_before = files(&a.saves);
    let backups_before = files(&a.backups);
    a.e.restore_version(&w3.world, &backup.id).await.unwrap();
    // With .2, .3 and .7 present the next slot is .4.
    assert_eq!(a.read("flower_hill.4.save").unwrap(), old);
    let mut after = files(&a.saves);
    after.retain(|(n, _)| n != "flower_hill.4.save");
    assert_eq!(after, saves_before);
    assert_eq!(files(&a.backups), backups_before);
    let s = a.state().await;
    let restored = s.worlds.iter().find(|w| w.slot.as_deref() == Some("flower_hill.4.save")).unwrap();
    assert!(!restored.shared && !restored.name_is_suggested);
    assert!(restored.name.starts_with(&w3.name) && restored.name.ends_with(')'), "{}", restored.name);
    // Restoring while the game has a world open is refused.
    a.load("flower_hill.save", 10);
    a.e.step().await;
    assert!(matches!(a.e.restore_version(&w3.world, &backup.id).await, Err(dts_api::ActionError::GameRunning)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_crew_version_whose_save_does_not_match_its_sha256_is_not_restored() {
    let (store, a, b, _crew, w) = crew_of_two().await;
    // a newer version arrives, so the first one is an earlier crew version on Ben's PC
    a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    b.sync().await;
    let bw = b.world(&w).await;
    let crew_version = bw.versions.iter().find(|v| v.id.starts_with("crew:") && !v.current).expect("an earlier crew version").id.clone();
    // The stored saves are damaged (still saves, but not the bytes their versions name).
    fn damage(dir: &Path) -> usize {
        let mut n = 0;
        for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()) {
            if e.is_dir() {
                n += damage(&e);
            } else if e.parent().is_some_and(|p| p.ends_with("blobs")) {
                std::fs::write(&e, make_save(FLOWER, STAMP, 5, b"damaged")).unwrap();
                n += 1;
            }
        }
        n
    }
    assert!(damage(store.path()) >= 2);
    let saves_before = files(&b.saves);
    let r = b.e.restore_version(&w, &crew_version).await;
    assert!(matches!(&r, Err(dts_api::ActionError::Other(m)) if m == "version damaged"), "{r:?}");
    assert_eq!(files(&b.saves), saves_before, "nothing written");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_game_next_to_an_earlier_world_is_noticed() {
    let a = dev("Anna", "1001").await;
    a.save("flower_hill.save", 1000, "first");
    a.sync().await;
    let first = a.only_world().await;
    let w = a.world(&first).await;
    assert!(w.name_is_suggested && w.name.starts_with("Flower Hill · started "), "{}", w.name);
    assert!(matches!(w.state, WorldState::OnlyHere));
    assert!(a.sink.notices.lock().unwrap().is_empty(), "saves found at the first start are no news");
    a.save("flower_hill.2.save", 60, "neu");
    a.e.step().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 2);
    let n = a.sink.notices.lock().unwrap().clone();
    assert!(
        n.iter().any(|n| matches!(&n.kind, NoticeKind::NewGameStarted { earlier_world: Some(e), .. } if *e == first)),
        "{n:?}"
    );
    a.e.dismiss_notice(&s.notices[0].id).await.unwrap();
    assert!(a.state().await.notices.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn engine_restart_keeps_device_crew_and_worlds() {
    let (store, a, _b, crew, w) = crew_of_two().await;
    let device = a.e.device().await;
    let data = a._dir.path().join("data");
    let acc = a.saves.parent().unwrap().to_path_buf();
    let running = Arc::new(AtomicBool::new(false));
    let r = running.clone();
    let cfg = EngineConfig {
        secrets: Secrets::File(data.join("secrets.json")),
        data_dir: data,
        game_dir: Some(acc),
        log_file: None,
        steam_dir: None,
        timings: timings(),
        app_version: "test".into(),
        platform: "windows".into(),
        game_running: Some(Arc::new(move || r.load(Ordering::SeqCst))),
        system_language: Some(Language::De),
    };
    a.e.stop();
    let e2 = Engine::new(cfg, builtin_connectors(), Arc::new(Rec::default())).await.unwrap();
    e2.catch_up().await;
    let s = e2.get_state().await;
    assert_eq!(s.device, device);
    assert_eq!(s.crews.len(), 1);
    assert_eq!(s.crews[0].crew, crew);
    let wv = s.worlds.iter().find(|x| x.world == w).unwrap();
    assert!(wv.shared && matches!(wv.state, WorldState::UpToDate), "{:?}", wv.state);
    drop(store);
}

#[tokio::test(flavor = "multi_thread")]
async fn new_games_are_shared_automatically_when_set() {
    let (_store, a, b, _crew, _w) = crew_of_two().await;
    let mut s = a.state().await.settings;
    s.share_new_automatically = true;
    a.e.set_settings(s).await.unwrap();
    let valley = make_save("sites/valley/valley.toml", [1; 8], 30, b"valley-new");
    std::fs::write(a.saves.join("valley.save"), &valley).unwrap();
    a.e.step().await;
    let new = a.state().await.worlds.into_iter().find(|w| w.site == "valley").unwrap();
    assert!(new.shared, "{:?}", new.state);
    // B has never been on Valley: the game's own sites ship with every install, so it is placed.
    b.sync().await;
    let bw = b.world(&new.world).await;
    assert!(matches!(bw.state, WorldState::UpToDate), "{:?}", bw.state);
    assert_eq!(b.read("valley.save").as_deref(), Some(&valley[..]));
}

#[tokio::test(flavor = "multi_thread")]
async fn background_tasks_carry_a_save_across_on_their_own() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    a.e.start();
    b.e.start();
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    // The poller runs once at start; nudge B's catch up as the 60 s timer would.
    for _ in 0..40 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        b.e.catch_up().await;
        if b.read("flower_hill.2.save").as_deref() == Some(anna2.as_slice()) {
            break;
        }
    }
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate));
    a.e.stop();
    b.e.stop();
}

// ---------------------------------------------------------------- deleted in the game

/// One private world with a backup, then its save is deleted in the game and the grace time passes.
async fn deleted_private() -> (Dev, String, Vec<u8>) {
    let a = dev("Anna", "1001").await;
    a.save("flower_hill.save", 1000, "now");
    let old = make_save(FLOWER, STAMP, 500, b"older");
    std::fs::write(a.backups.join("flower_hill-20261213-111928.save"), &old).unwrap();
    a.sync().await;
    let w = a.only_world().await;
    std::fs::remove_file(a.saves.join("flower_hill.save")).unwrap();
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::OnlyHere), "still within the grace time");
    tokio::time::sleep(Duration::from_millis(450)).await;
    a.sync().await;
    (a, w, old)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_private_world_stays_listed_and_can_be_played_again_or_removed() {
    let (a, w, old) = deleted_private().await;
    let v = a.world(&w).await;
    assert!(matches!(v.state, WorldState::DeletedInGame), "{:?}", v.state);
    assert!(v.game_row.is_none() && v.last_played.is_some() && v.name_is_suggested);
    assert_eq!(v.play_ticks, 500, "described by the newest backup");
    let backup = v.versions.iter().find(|x| x.id.starts_with("backup:")).expect("backup listed").clone();
    assert!(backup.on_this_pc && !backup.current && v.versions.len() == 1);
    // Still deleted after more rounds.
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::DeletedInGame));
    // "Play this version again": a new save in the lowest free slot, the deleted world stays.
    let backups_before = files(&a.backups);
    a.e.restore_version(&w, &backup.id).await.unwrap();
    assert_eq!(a.read("flower_hill.save").unwrap(), old);
    a.sync().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 2);
    assert!(matches!(a.world(&w).await.state, WorldState::DeletedInGame));
    let restored = s.worlds.iter().find(|x| x.world != w).unwrap();
    assert!(matches!(restored.state, WorldState::OnlyHere) && restored.slot.as_deref() == Some("flower_hill.save"));
    // A world whose save exists cannot be removed; a deleted one can, and the backups stay.
    assert!(matches!(a.e.remove_world(&restored.world).await, Err(dts_api::ActionError::NotAllowed)));
    a.e.remove_world(&w).await.unwrap();
    a.sync().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 1);
    assert_eq!(s.worlds[0].world, restored.world);
    assert_eq!(files(&a.backups), backups_before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_world_returns_to_normal_when_the_same_save_reappears() {
    let (a, w, _old) = deleted_private().await;
    assert!(matches!(a.world(&w).await.state, WorldState::DeletedInGame));
    a.save("flower_hill.save", 1000, "now");
    a.sync().await;
    assert_eq!(a.only_world().await, w);
    let v = a.world(&w).await;
    assert!(matches!(v.state, WorldState::OnlyHere), "{:?}", v.state);
    assert!(v.game_row.is_some() && v.versions[0].current);
}

#[tokio::test(flavor = "multi_thread")]
async fn another_save_under_the_name_of_a_deleted_world_is_a_new_world() {
    let (a, w, _old) = deleted_private().await;
    a.save("flower_hill.save", 30, "new game");
    a.sync().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 2);
    assert!(matches!(a.world(&w).await.state, WorldState::DeletedInGame));
    assert!(a.world(&w).await.versions.iter().any(|x| x.id.starts_with("backup:")), "backups stay with the deleted world");
    let new = s.worlds.iter().find(|x| x.world != w).unwrap();
    assert!(matches!(new.state, WorldState::OnlyHere) && new.slot.as_deref() == Some("flower_hill.save"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_gone_while_the_app_was_closed_is_deleted_at_the_first_scan() {
    let a = dev("Anna", "1001").await;
    a.save("flower_hill.save", 1000, "now");
    a.sync().await;
    let w = a.only_world().await;
    a.e.stop();
    std::fs::remove_file(a.saves.join("flower_hill.save")).unwrap();
    let data = a._dir.path().join("data");
    let cfg = EngineConfig {
        secrets: Secrets::File(data.join("secrets.json")),
        data_dir: data,
        game_dir: Some(a.saves.parent().unwrap().to_path_buf()),
        log_file: None,
        steam_dir: None,
        timings: Timings { gone: Duration::from_secs(3600), ..timings() },
        app_version: "test".into(),
        platform: "windows".into(),
        game_running: Some(Arc::new(|| false)),
        system_language: Some(Language::En),
    };
    let e2 = Engine::new(cfg, builtin_connectors(), Arc::new(Rec::default())).await.unwrap();
    e2.step().await;
    let s = e2.get_state().await;
    assert_eq!(s.worlds.len(), 1);
    assert!(matches!(s.worlds[0].state, WorldState::DeletedInGame), "{:?}", s.worlds[0].state);
    assert_eq!(s.worlds[0].world, w);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_shared_world_is_placed_again_only_when_a_newer_version_arrives() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    let slot = "flower_hill.2.save";
    std::fs::remove_file(b.saves.join(slot)).unwrap();
    b.sync().await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    b.sync().await;
    let bw = b.world(&w).await;
    assert!(matches!(bw.state, WorldState::DeletedInGame) && bw.shared, "{:?}", bw.state);
    assert!(bw.versions.iter().any(|v| v.in_crew), "the crew's versions stay listed");
    b.sync().await;
    assert_eq!(b.read(slot), None, "not placed again");
    // "Play this version again" brings it back now, as a new save; the world stays deleted until
    // a newer version arrives.
    let crew_version = bw.versions.iter().find(|v| v.id.starts_with("crew:")).unwrap().id.clone();
    b.e.restore_version(&w, &crew_version).await.unwrap();
    assert!(b.state().await.worlds.iter().any(|x| x.world != w && matches!(x.state, WorldState::OnlyHere)));
    assert!(matches!(b.world(&w).await.state, WorldState::DeletedInGame));
    // Anna saves a newer version: Ben's PC places it and the world is normal again.
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    b.sync().await;
    let bw = b.world(&w).await;
    assert!(matches!(bw.state, WorldState::UpToDate), "{:?}", bw.state);
    assert_eq!(b.read(bw.slot.as_deref().unwrap()).unwrap(), anna2);
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate));
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_deleted_shared_world_keeps_it_off_the_list_and_the_crew_untouched() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    assert!(matches!(b.e.remove_world(&w).await, Err(dts_api::ActionError::NotAllowed)));
    std::fs::remove_file(b.saves.join("flower_hill.2.save")).unwrap();
    b.sync().await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    b.sync().await;
    b.e.remove_world(&w).await.unwrap();
    assert!(b.state().await.worlds.iter().all(|x| x.world != w));
    b.sync().await;
    assert!(b.state().await.worlds.iter().all(|x| x.world != w), "the crew's copy is not placed again");
    // Even a newer version does not bring it back on this PC; the others are unaffected.
    a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    b.sync().await;
    assert!(b.state().await.worlds.iter().all(|x| x.world != w));
    assert_eq!(b.read("flower_hill.2.save"), None);
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate));
}

// ---------------------------------------------------------------- stop sharing after a delete

impl Dev {
    /// A new engine on the same data folder, as after closing and reopening the app.
    async fn restart(&mut self) {
        self.restart_with(timings(), builtin_connectors()).await;
    }

    async fn restart_with(&mut self, timings: Timings, connectors: Vec<Arc<dyn Connector>>) {
        self.e.stop();
        let dir = self._dir.path();
        let r = self.running.clone();
        let cfg = EngineConfig {
            secrets: Secrets::File(dir.join("data/secrets.json")),
            data_dir: dir.join("data"),
            game_dir: self.saves.parent().map(|p| p.to_path_buf()),
            log_file: None,
            steam_dir: Some(dir.join("Steam")),
            timings,
            app_version: "test".into(),
            platform: "windows".into(),
            game_running: Some(Arc::new(move || r.load(Ordering::SeqCst))),
            system_language: Some(Language::En),
        };
        self.e = Engine::new(cfg, connectors, self.sink.clone()).await.unwrap();
    }
}

/// B deletes the placed save and the grace time passes.
async fn delete_on_b(b: &Dev, w: &str) {
    std::fs::remove_file(b.saves.join("flower_hill.2.save")).unwrap();
    b.sync().await;
    tokio::time::sleep(Duration::from_millis(450)).await;
    b.sync().await;
    assert!(matches!(b.world(w).await.state, WorldState::DeletedInGame), "{:?}", b.world(w).await.state);
}

async fn assert_private_deleted_and_nothing_placed(a: &Dev, b: &mut Dev, w: &str) {
    for _ in 0..2 {
        b.sync().await;
        assert!(b.read("flower_hill.2.save").is_none(), "nothing placed on B");
        let v = b.world(w).await;
        assert!(!v.shared && matches!(v.state, WorldState::DeletedInGame), "{:?}", v.state);
    }
    // A saves a newer version: nothing arrives on B, A keeps working.
    a.play("flower_hill.save", 3000, "anna-3");
    a.sync().await;
    b.sync().await;
    assert!(b.read("flower_hill.2.save").is_none());
    assert!(a.world(w).await.shared);
    assert!(matches!(a.world(w).await.state, WorldState::UpToDate), "{:?}", a.world(w).await.state);
    b.restart().await;
    b.sync().await;
    b.sync().await;
    assert!(b.read("flower_hill.2.save").is_none(), "nothing placed after restart");
    let v = b.world(w).await;
    assert!(!v.shared && matches!(v.state, WorldState::DeletedInGame), "{:?}", v.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_sharing_after_deleting_the_save_places_nothing_again() {
    let (_store, a, mut b, _crew, w) = crew_of_two().await;
    delete_on_b(&b, &w).await;
    b.e.stop_sharing(&w).await.unwrap();
    assert_private_deleted_and_nothing_placed(&a, &mut b, &w).await;
    // The world can still be removed from the list.
    b.e.remove_world(&w).await.unwrap();
    b.sync().await;
    b.restart().await;
    b.sync().await;
    assert!(b.state().await.worlds.iter().all(|x| x.world != w));
    assert!(b.read("flower_hill.2.save").is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_the_save_after_stop_sharing_places_nothing_again() {
    let (_store, a, mut b, _crew, w) = crew_of_two().await;
    b.e.stop_sharing(&w).await.unwrap();
    delete_on_b(&b, &w).await;
    assert_private_deleted_and_nothing_placed(&a, &mut b, &w).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn removing_a_deleted_shared_world_places_nothing_again() {
    let (_store, a, mut b, _crew, w) = crew_of_two().await;
    delete_on_b(&b, &w).await;
    b.e.remove_world(&w).await.unwrap();
    for _ in 0..2 {
        b.sync().await;
    }
    a.play("flower_hill.save", 3000, "anna-3");
    a.sync().await;
    b.sync().await;
    b.restart().await;
    b.sync().await;
    assert!(b.read("flower_hill.2.save").is_none());
    assert!(b.state().await.worlds.iter().all(|x| x.world != w));
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate));
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_sharing_a_present_world_then_a_newer_version_places_nothing() {
    let (_store, a, mut b, _crew, w) = crew_of_two().await;
    b.e.stop_sharing(&w).await.unwrap();
    a.play("flower_hill.save", 3000, "anna-3");
    a.sync().await;
    b.sync().await;
    b.restart().await;
    b.sync().await;
    assert!(b.read("flower_hill.3.save").is_none());
    assert!(b.read("flower_hill.2.save").unwrap().ends_with(b"anna-1"));
    assert!(!b.world(&w).await.shared);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_who_joins_while_the_app_runs_shows_at_the_next_poll() {
    let store = tempfile::tempdir().unwrap();
    let a = dev("Anna", "1001").await;
    let b = dev("Ben", "1002").await;
    let link = a.e.create_crew_folder("Sunday Diggers", &store.path().to_string_lossy()).await.unwrap();
    a.sync().await;
    assert_eq!(a.state().await.crews[0].members.len(), 1);
    b.e.join_crew(&link).await.unwrap();
    a.e.catch_up().await;
    let members = a.state().await.crews[0].members.clone();
    assert_eq!(members.len(), 2, "{members:?}");
    // A changed member file shows at the next poll too.
    b.log("Dirt Town 0.3.0 (aaaaaaaaaaaa), data x");
    b.e.step().await;
    b.e.catch_up().await;
    a.e.catch_up().await;
    let m = a.state().await.crews[0].members.iter().find(|m| m.name == "Ben").cloned().unwrap();
    assert_eq!(m.game_version.as_deref(), Some("0.3.0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_steam_update_during_the_session_reaches_the_state_and_the_crew() {
    let (_store, a, b, _crew, _w) = crew_of_two().await;
    a.sync().await;
    b.sync().await;
    let anna = |s: &AppState| s.crews[0].members.iter().find(|m| m.name == "Anna").cloned().unwrap();
    assert!(!a.state().await.game.update_waiting);
    // Steam starts an update: the build in the manifest is behind the target.
    a.manifest(27290801, 27300000);
    a.e.step().await;
    let g = a.state().await.game;
    assert!(g.update_waiting);
    assert_eq!(g.steam_build, Some(27290801));
    assert!(anna(&a.state().await).update_waiting, "own member entry follows at once");
    b.e.catch_up().await;
    let s = b.state().await;
    assert!(anna(&s).update_waiting, "member file rewritten promptly");
    assert!(s.crews[0].differences.iter().any(|d| matches!(d, dts_api::Difference::UpdateWaiting { name, .. } if name == "Anna")), "{:?}", s.crews[0].differences);
    // The update lands.
    a.manifest(27300000, 27300000);
    a.e.step().await;
    let g = a.state().await.game;
    assert!(!g.update_waiting);
    assert_eq!(g.steam_build, Some(27300000));
    b.e.catch_up().await;
    let s = b.state().await;
    assert!(!anna(&s).update_waiting);
    assert!(!s.crews[0].differences.iter().any(|d| matches!(d, dts_api::Difference::UpdateWaiting { .. })), "{:?}", s.crews[0].differences);
}

/// A runs with its poller; B joins afterwards. Returns whether A lists B within `wait`.
async fn sees_new_member(a: &Dev, b: &Dev, link: &str, wait: Duration) -> bool {
    b.e.join_crew(link).await.unwrap();
    let end = std::time::Instant::now() + wait;
    while std::time::Instant::now() < end {
        if a.state().await.crews[0].members.len() == 2 {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    false
}

async fn polling_pair(slow: u64, active: u64) -> (tempfile::TempDir, Dev, Dev, String) {
    let store = tempfile::tempdir().unwrap();
    let t = Timings { poll: Duration::from_secs(slow), poll_active: Duration::from_millis(active), ..timings() };
    let a = dev_with("Anna", "1001", t).await;
    let b = dev("Ben", "1002").await;
    let link = a.e.create_crew_folder("Sunday Diggers", &store.path().to_string_lossy()).await.unwrap();
    (store, a, b, link)
}

#[tokio::test(flavor = "multi_thread")]
async fn polling_is_slow_while_hidden_and_idle_and_fast_when_the_window_shows() {
    let (_s, a, b, link) = polling_pair(3600, 100).await;
    a.e.start();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!sees_new_member(&a, &b, &link, Duration::from_millis(700)).await, "hidden and idle: slow pace");
    // The window shows: an immediate poll, then the fast pace.
    a.e.set_window_visible(true).await;
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while a.state().await.crews[0].members.len() < 2 && std::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(a.state().await.crews[0].members.len(), 2);
    a.e.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn polling_is_fast_while_the_window_is_visible() {
    let (_s, a, b, link) = polling_pair(3600, 100).await;
    a.e.set_window_visible(true).await;
    a.e.start();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(sees_new_member(&a, &b, &link, Duration::from_secs(3)).await);
    a.e.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn polling_is_fast_while_the_game_runs() {
    let (_s, a, b, link) = polling_pair(3600, 100).await;
    a.running.store(true, Ordering::SeqCst);
    a.e.start();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(sees_new_member(&a, &b, &link, Duration::from_secs(3)).await);
    a.e.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_start_polls_at_once() {
    // Both paces slow: only the game start can bring the poll forward.
    let (_s, a, b, link) = polling_pair(3600, 3_600_000).await;
    a.e.start();
    tokio::time::sleep(Duration::from_millis(200)).await;
    b.e.join_crew(&link).await.unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(a.state().await.crews[0].members.len(), 1);
    a.running.store(true, Ordering::SeqCst);
    let end = std::time::Instant::now() + Duration::from_secs(3);
    while a.state().await.crews[0].members.len() < 2 && std::time::Instant::now() < end {
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(a.state().await.crews[0].members.len(), 2);
    a.e.stop();
}

// ---------------------------------------------------------------- claims during transfers

/// What the wrapped folder storage does differently (all off by default).
#[derive(Default)]
struct Hooks {
    /// Milliseconds a blob upload, a version file upload, a blob download takes (a slow line).
    blob_write: AtomicU64,
    version_write: AtomicU64,
    blob_read: AtomicU64,
    /// Blob uploads are refused as too large; `blob_writes` counts the attempts.
    too_large: AtomicBool,
    blob_writes: AtomicU64,
    /// The listing gives claim files' times to the minute only (a storage with a coarse clock).
    coarse: AtomicBool,
    /// Every join issues a new key and the device's old key stops working (as a crew Worker
    /// without device binding did); the current key per device.
    rotate: AtomicBool,
    keys: Mutex<std::collections::HashMap<String, String>>,
    next_key: AtomicU64,
    /// The storage can't be reached.
    offline: AtomicBool,
    /// `upgrade` calls, and whether the next one fails.
    upgrades: AtomicU64,
    upgrade_fails: AtomicBool,
    /// Whether the next `upgrade` call fails on the network instead (storage not reached).
    upgrade_network_fails: AtomicBool,
    /// The largest blob the storage takes (0: the folder's own limit), and whether an update of
    /// the storage would raise it.
    limit: AtomicU64,
    needs_update: AtomicBool,
    /// Blob uploads fail with this.
    fail: Mutex<Option<StoreError>>,
    /// What `usage` answers (to anyone: the engine decides who sees it), and how often it was asked.
    usage: Mutex<Option<StoreUsage>>,
    usage_calls: AtomicU64,
}

/// Folder storage with [`Hooks`].
struct SlowConnector {
    inner: Arc<dyn Connector>,
    hooks: Arc<Hooks>,
}

struct SlowStore {
    inner: Arc<dyn CrewStore>,
    hooks: Arc<Hooks>,
    /// With `rotate`: the key this store was given, and its device.
    key: Option<(String, String)>,
}

fn slow_folder() -> (Arc<Hooks>, Arc<dyn Connector>) {
    let hooks = Arc::new(Hooks::default());
    let inner = builtin_connectors().into_iter().find(|c| c.kind() == StoreKind::Folder).unwrap();
    (hooks.clone(), Arc::new(SlowConnector { inner, hooks }))
}

async fn pause(ms: &AtomicU64) {
    let ms = ms.load(Ordering::SeqCst);
    if ms > 0 {
        tokio::time::sleep(Duration::from_millis(ms)).await;
    }
}

impl SlowStore {
    fn gate(&self) -> Result<(), StoreError> {
        if self.hooks.offline.load(Ordering::SeqCst) {
            return Err(StoreError::Network);
        }
        match &self.key {
            Some((device, key)) if self.hooks.keys.lock().unwrap().get(device) != Some(key) => Err(StoreError::Removed),
            _ => Ok(()),
        }
    }
}

#[async_trait]
impl Store for SlowStore {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError> {
        self.gate()?;
        let mut v = self.inner.list(prefix).await?;
        if self.hooks.coarse.load(Ordering::SeqCst) {
            for e in v.iter_mut().filter(|e| e.path.starts_with("batons/")) {
                e.written_at = format!("{}:00Z", &e.written_at[..16]);
            }
        }
        Ok(v)
    }
    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        self.gate()?;
        if path.contains("/blobs/") {
            pause(&self.hooks.blob_read).await;
        }
        self.inner.read(path).await
    }
    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.gate()?;
        if path.contains("/blobs/") {
            self.hooks.blob_writes.fetch_add(1, Ordering::SeqCst);
            if self.hooks.too_large.load(Ordering::SeqCst) {
                return Err(StoreError::TooLarge);
            }
            let limit = self.hooks.limit.load(Ordering::SeqCst);
            if limit > 0 && data.len() as u64 > limit {
                return Err(StoreError::TooLarge);
            }
            if let Some(e) = self.hooks.fail.lock().unwrap().clone() {
                return Err(e);
            }
            pause(&self.hooks.blob_write).await;
        }
        if path.contains("/v/") {
            pause(&self.hooks.version_write).await;
        }
        self.inner.write_new(path, data).await
    }
    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.gate()?;
        self.inner.write_own(path, data).await
    }
    async fn delete(&self, path: &str) -> Result<(), StoreError> {
        self.gate()?;
        self.inner.delete(path).await
    }
    async fn now(&self) -> Result<String, StoreError> {
        self.gate()?;
        self.inner.now().await
    }
    async fn file_limit(&self) -> Result<FileLimit, StoreError> {
        self.gate()?;
        match self.hooks.limit.load(Ordering::SeqCst) {
            0 => self.inner.file_limit().await,
            max => Ok(FileLimit { max, needs_update: self.hooks.needs_update.load(Ordering::SeqCst) }),
        }
    }
}

#[async_trait]
impl CrewStore for SlowStore {
    async fn managers(&self) -> Result<Vec<String>, StoreError> {
        self.gate()?;
        self.inner.managers().await
    }
    async fn make_manager(&self, device: &str) -> Result<(), StoreError> {
        self.inner.make_manager(device).await
    }
    async fn step_down(&self) -> Result<(), StoreError> {
        self.inner.step_down().await
    }
    async fn remove_member(&self, device: &str) -> Result<(), StoreError> {
        self.inner.remove_member(device).await
    }
    async fn renew_invite(&self) -> Result<String, StoreError> {
        self.inner.renew_invite().await
    }
    async fn invite_link(&self) -> Result<Option<String>, StoreError> {
        self.gate()?;
        self.inner.invite_link().await
    }
    async fn usage(&self) -> Result<Option<StoreUsage>, StoreError> {
        self.gate()?;
        self.hooks.usage_calls.fetch_add(1, Ordering::SeqCst);
        Ok(self.hooks.usage.lock().unwrap().clone())
    }
}

impl SlowConnector {
    fn wrap(&self, c: Connected, device: &str) -> Connected {
        let mut c = c;
        let mut key = None;
        if self.hooks.rotate.load(Ordering::SeqCst) {
            let k = format!("key-{}", self.hooks.next_key.fetch_add(1, Ordering::SeqCst));
            self.hooks.keys.lock().unwrap().insert(device.to_string(), k.clone());
            c.secret = k.clone();
            key = Some((device.to_string(), k));
        }
        Connected { store: Arc::new(SlowStore { inner: c.store, hooks: self.hooks.clone(), key }), ..c }
    }
}

#[async_trait]
impl Connector for SlowConnector {
    fn kind(&self) -> StoreKind {
        self.inner.kind()
    }
    fn handles(&self, link: &str) -> bool {
        self.inner.handles(link)
    }
    async fn create(
        &self,
        name: &str,
        credential: &str,
        device: &str,
        member_name: &str,
        progress: &(dyn Fn(&str, f32) + Send + Sync),
    ) -> Result<Connected, ActionError> {
        Ok(self.wrap(self.inner.create(name, credential, device, member_name, progress).await?, device))
    }
    async fn preview(&self, link: &str) -> Result<JoinPreview, ActionError> {
        self.inner.preview(link).await
    }
    async fn join(&self, link: &str, device: &str, member_name: &str) -> Result<Connected, ActionError> {
        Ok(self.wrap(self.inner.join(link, device, member_name).await?, device))
    }
    async fn reconnect(&self, address: &CrewAddress, secret: &str, device: &str) -> Result<Arc<dyn CrewStore>, ActionError> {
        let store = self.inner.reconnect(address, secret, device).await?;
        let key = self.hooks.rotate.load(Ordering::SeqCst).then(|| (device.to_string(), secret.to_string()));
        Ok(Arc::new(SlowStore { inner: store, hooks: self.hooks.clone(), key }))
    }
    async fn upgrade(&self, _address: &CrewAddress, credential: &str) -> Result<bool, ActionError> {
        assert_eq!(credential, "tok");
        self.hooks.upgrades.fetch_add(1, Ordering::SeqCst);
        if self.hooks.upgrade_fails.swap(false, Ordering::SeqCst) {
            return Err(ActionError::Store(StoreError::Rejected));
        }
        if self.hooks.upgrade_network_fails.swap(false, Ordering::SeqCst) {
            return Err(ActionError::Store(StoreError::Network));
        }
        Ok(true)
    }
}

fn renewing() -> Timings {
    Timings { renew: Duration::from_millis(100), ..timings() }
}

fn stopped(st: &WorldState) -> bool {
    matches!(st, WorldState::StoppedResponding { .. })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claim_stays_fresh_while_a_slow_upload_is_in_flight() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", renewing(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    // A plays; the upload of every autosave takes three times as long as a claim may stay silent.
    a.load("flower_hill.save", 1000);
    a.e.step().await;
    b.sync().await;
    assert!(matches!(b.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Anna"));
    hooks.blob_write.store(3000, Ordering::SeqCst);
    a.e.start();
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    let (mut sending, mut seen) = (false, 0);
    let end = std::time::Instant::now() + Duration::from_millis(3400);
    while std::time::Instant::now() < end {
        sending |= matches!(a.world(&w).await.state, WorldState::Sending { .. });
        b.e.catch_up().await;
        let st = b.world(&w).await.state;
        assert!(!stopped(&st), "A's claim went stale during its upload: {st:?}");
        seen += matches!(st, WorldState::Playing { .. }) as u32;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(sending, "the upload was meant to be in flight");
    assert!(seen > 20, "{seen}");
    // The upload ends and the version reaches B.
    let end = std::time::Instant::now() + Duration::from_secs(12);
    while b.read("flower_hill.2.save").as_deref() != Some(anna2.as_slice()) && std::time::Instant::now() < end {
        b.e.catch_up().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(
        b.read("flower_hill.2.save").as_deref(),
        Some(anna2.as_slice()),
        "A: {:?}, B: {:?}, B files: {:?}",
        a.world(&w).await.state,
        b.world(&w).await.state,
        files(&b.saves).iter().map(|(n, c)| (n.clone(), c.len())).collect::<Vec<_>>()
    );
    a.e.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_engine_is_free_while_a_save_travels() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", timings(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, _b, _crew, w) = crew_of(a, b, 39).await;
    hooks.blob_write.store(1500, Ordering::SeqCst);
    a.play("flower_hill.save", 2000, "anna-2");
    let round = {
        let e = a.e.clone();
        tokio::spawn(async move { e.step().await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    // An action needing the engine lock does not wait for the upload.
    let t = std::time::Instant::now();
    a.e.rename_world(&w, "Sand pit").await.unwrap();
    assert!(t.elapsed() < Duration::from_millis(500), "{:?}", t.elapsed());
    assert!(matches!(a.world(&w).await.state, WorldState::Sending { .. }));
    round.await.unwrap();
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claim_renewed_by_its_task_goes_stale_when_the_task_stops() {
    let b = dev_with("Ben", "1002", renewing()).await;
    let a = dev("Anna", "1001").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    b.load("flower_hill.2.save", 1000);
    b.e.step().await;
    b.e.start();
    // Three times the stale time with no round of A in between: still fresh.
    for _ in 0..6 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        a.e.catch_up().await;
        let st = a.world(&w).await.state;
        assert!(matches!(st, WorldState::Playing { ref name, .. } if name == "Ben"), "{st:?}");
    }
    b.e.stop();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    a.e.catch_up().await;
    let st = a.world(&w).await.state;
    assert!(stopped(&st), "{st:?}");
}

// ---------------------------------------------------------------- game updates and save formats

/// A saves in `format` with Steam build `a_build`; B (old format 39 files) is bare or has the default build.
async fn format_pair(format: u32, a_build: u64, b_bare: bool) -> (tempfile::TempDir, Dev, Dev, String, String) {
    let a = dev("Anna", "1001").await;
    a.manifest(a_build, a_build);
    let b = dev_full("Ben", "1002", timings(), builtin_connectors(), b_bare).await;
    crew_of(a, b, format).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_newer_format_from_the_same_game_build_is_placed() {
    let (_store, a, b, _crew, w) = format_pair(40, 27290801, false).await;
    assert_eq!(b.read("flower_hill.2.save"), a.read("flower_hill.save"));
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_from_a_newer_game_build_waits_for_the_update() {
    let (_store, _a, b, _crew, w) = format_pair(40, 27300000, false).await;
    assert_eq!(b.read("flower_hill.2.save"), None);
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::CantPlace { needs_update: true, .. }), "{st:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_known_build_a_newer_format_waits_for_the_update() {
    let (_store, _a, b, _crew, w) = format_pair(40, 27290801, true).await;
    assert_eq!(b.read("flower_hill.2.save"), None);
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::CantPlace { needs_update: true, .. }), "{st:?}");
}

// ---------------------------------------------------------------- review findings (2026-12-13)

fn removed_notice(d: &Dev) -> bool {
    d.sink.notices.lock().unwrap().iter().any(|n| matches!(n.kind, NoticeKind::Removed { .. }))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_listed_between_its_blob_and_its_version_file_is_not_pruned() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", timings(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    // A's version file follows its blob only after a while.
    hooks.version_write.store(1200, Ordering::SeqCst);
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    let up = {
        let e = a.e.clone();
        tokio::spawn(async move { e.step().await })
    };
    tokio::time::sleep(Duration::from_millis(400)).await;
    // B lists the crew between the two writes, then prunes.
    b.e.catch_up().await;
    up.await.unwrap();
    b.e.catch_up().await;
    assert_eq!(b.read("flower_hill.2.save").as_deref(), Some(&anna2[..]), "{:?}", b.world(&w).await.state);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_placing_is_not_written_when_the_game_loads_the_world_during_the_download() {
    let (hooks, slow) = slow_folder();
    let a = dev("Anna", "1001").await;
    let b = dev_full("Ben", "1002", timings(), vec![slow], false).await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    let slot = "flower_hill.2.save"; // made by B's app, so a newer version may replace it
    let anna1 = b.read(slot).unwrap();
    // B's game shows the main menu.
    b.running.store(true, Ordering::SeqCst);
    b.e.step().await;
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    hooks.blob_read.store(1000, Ordering::SeqCst);
    let round = {
        let e = b.e.clone();
        tokio::spawn(async move { e.catch_up().await })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Ben loads the world while its newer version downloads.
    b.load(slot, 1000);
    round.await.unwrap();
    assert_eq!(b.read(slot).unwrap(), anna1, "the world the game just loaded was overwritten");
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::WaitingForGame { ref from } if from == "Anna"), "{st:?}");
    // Once the game is closed, the newer version lands.
    hooks.blob_read.store(0, Ordering::SeqCst);
    b.quit();
    b.e.step().await;
    assert_eq!(b.read(slot).unwrap(), anna2);
}

/// Anna deletes the shared world in the game and starts "Neu" on the same site; the game gives
/// the new game the deleted world's file name.
async fn new_game_under_the_name(restart: bool) {
    let (_store, mut a, b, _crew, w) = crew_of_two().await;
    if restart {
        a.e.stop(); // the app is closed meanwhile
    }
    std::fs::remove_file(a.saves.join("flower_hill.save")).unwrap();
    let neu = a.save("flower_hill.save", 30, "neu");
    if restart {
        a.restart().await;
    }
    a.sync().await;
    a.sync().await;
    let s = a.state().await;
    assert_eq!(s.worlds.len(), 2, "{:?}", s.worlds.iter().map(|x| (&x.name, &x.slot, &x.state)).collect::<Vec<_>>());
    let aw = a.world(&w).await;
    assert!(aw.shared && matches!(aw.state, WorldState::DeletedInGame), "{:?}", aw.state);
    let new = s.worlds.iter().find(|x| x.world != w).unwrap();
    assert!(!new.shared && new.slot.as_deref() == Some("flower_hill.save"), "{:?}", new.state);
    assert_eq!(a.read("flower_hill.save").unwrap(), neu);
    // Nothing reached the crew: B keeps the world as it was.
    b.sync().await;
    assert!(b.read("flower_hill.2.save").unwrap().ends_with(b"anna-1"));
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_game_under_a_shared_worlds_file_name_is_a_new_world_not_its_next_version() {
    new_game_under_the_name(false).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_game_under_a_shared_worlds_file_name_while_the_app_was_closed_is_a_new_world() {
    new_game_under_the_name(true).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_removed_member_cant_come_back_with_the_old_link() {
    let (_store, a, b, crew, _w) = crew_of_two().await;
    let old = a.state().await.crews[0].invite_link.clone().unwrap();
    let ben = b.e.device().await;
    a.e.remove_member(&crew, &ben).await.unwrap();
    let new = a.state().await.crews[0].invite_link.clone().unwrap();
    assert_ne!(new, old, "the manager gets a new link");
    b.sync().await;
    assert!(removed_notice(&b));
    assert!(matches!(b.e.join_crew(&old).await, Err(ActionError::Store(StoreError::LinkRenewed))));
    // A new invite from the manager brings B back.
    b.e.join_crew(&new).await.unwrap();
    b.sync().await;
    assert_eq!(b.state().await.crews.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_the_invite_link_again_keeps_this_pc_in_the_crew() {
    let (hooks, keyed) = slow_folder();
    hooks.rotate.store(true, Ordering::SeqCst);
    let a = dev("Anna", "1001").await;
    let b = dev_full("Ben", "1002", timings(), vec![keyed], false).await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    let link = a.state().await.crews[0].invite_link.clone().unwrap();
    b.e.join_crew(&link).await.unwrap();
    // B still syncs.
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    b.sync().await;
    assert!(!removed_notice(&b), "B was logged out by its own second join");
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_claim_is_kept_until_the_last_save_is_in_the_crew() {
    let a = dev_with("Anna", "1001", Timings { settle: Duration::from_millis(500), ..timings() }).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    a.load("flower_hill.save", 1000);
    a.e.step().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Anna"));
    // Anna saves and is back in the main menu at once; the save has not settled yet.
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    a.log("net: left the session, 0.00 s to send what was queued");
    a.log("main menu");
    a.e.step().await;
    b.e.catch_up().await;
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::Playing { ref name, .. } if name == "Anna"), "released before the last save was sent: {st:?}");
    // The save settles: uploaded first, then released.
    tokio::time::sleep(Duration::from_millis(600)).await;
    a.e.step().await;
    b.sync().await;
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_the_crew_refuses_keeps_the_crew_and_the_claim_and_is_not_sent_again() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", timings(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    a.load("flower_hill.save", 1000);
    a.e.step().await;
    b.e.catch_up().await;
    let WorldState::Playing { since, .. } = b.world(&w).await.state else { panic!("not claimed") };
    // The save grew past what the storage takes.
    hooks.too_large.store(true, Ordering::SeqCst);
    a.play("flower_hill.save", 2000, "anna-big");
    let tries = hooks.blob_writes.load(Ordering::SeqCst);
    for _ in 0..4 {
        a.e.step().await;
        a.e.catch_up().await;
        tokio::time::sleep(Duration::from_millis(400)).await;
    }
    assert_eq!(hooks.blob_writes.load(Ordering::SeqCst) - tries, 1, "the refused save was sent again unchanged");
    assert!(matches!(a.world(&w).await.state, WorldState::TooLarge { .. }), "{:?}", a.world(&w).await.state);
    // The claim stayed: renewed all along, same `since`.
    b.e.catch_up().await;
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::Playing { since: ref s, ref name, .. } if *s == since && name == "Anna"), "{st:?}");
    // The crew stays reachable: B's renaming reaches A.
    b.e.rename_world(&w, "Sand pit").await.unwrap();
    a.e.catch_up().await;
    assert_eq!(a.world(&w).await.name, "Sand pit");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_start_during_a_download_is_noticed() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", timings(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    // Ben plays with a mod Anna lacks.
    let m = b.saves.parent().unwrap().join("mods").join("bigtruck");
    std::fs::create_dir_all(&m).unwrap();
    std::fs::write(m.join("mod.toml"), "id = \"bigtruck\"\nname = \"Big Truck\"\n").unwrap();
    b.e.step().await;
    b.play("flower_hill.2.save", 2000, "ben-2");
    b.sync().await;
    // Anna's game starts while that version downloads.
    hooks.blob_read.store(800, Ordering::SeqCst);
    let round = {
        let e = a.e.clone();
        tokio::spawn(async move { e.catch_up().await })
    };
    tokio::time::sleep(Duration::from_millis(250)).await;
    a.running.store(true, Ordering::SeqCst);
    round.await.unwrap();
    a.e.step().await;
    let n = a.sink.notices.lock().unwrap().clone();
    assert!(n.iter().any(|n| matches!(&n.kind, NoticeKind::ModWarning { world } if *world == w)), "{n:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaving_a_crew_clears_a_waiting_placement() {
    let (_store, a, b, crew, w) = crew_of_two().await;
    b.load("flower_hill.2.save", 1000);
    b.e.step().await;
    a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::WaitingForGame { .. }), "{:?}", b.world(&w).await.state);
    b.e.leave_crew(&crew).await.unwrap();
    b.e.step().await;
    let st = b.world(&w).await.state;
    assert!(matches!(st, WorldState::YouArePlaying), "{st:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_game_waits_for_a_reachable_crew_to_be_shared_automatically() {
    let (hooks, slow) = slow_folder();
    let a = dev_full("Anna", "1001", timings(), vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, _b, _crew, _w) = crew_of(a, b, 39).await;
    let mut s = a.state().await.settings;
    s.share_new_automatically = true;
    a.e.set_settings(s).await.unwrap();
    // The crew is out of reach for a moment.
    hooks.offline.store(true, Ordering::SeqCst);
    a.e.catch_up().await;
    std::fs::write(a.saves.join("valley.save"), make_save("sites/valley/valley.toml", [1; 8], 30, b"valley-new")).unwrap();
    a.e.step().await;
    hooks.offline.store(false, Ordering::SeqCst);
    a.e.catch_up().await;
    a.e.step().await;
    let new = a.state().await.worlds.into_iter().find(|w| w.site == "valley").unwrap();
    assert!(new.shared, "{:?}", new.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_claim_left_by_a_restart_is_released_when_the_world_is_closed() {
    let (_store, mut a, b, _crew, w) = crew_of_two().await;
    a.load("flower_hill.save", 1000);
    a.e.step().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::Playing { ref name, .. } if name == "Anna"));
    // The app restarts (update, crash, Quit) and the game closes before its first round.
    a.quit();
    a.restart().await;
    a.e.step().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_release_in_the_same_second_as_the_claim_is_seen() {
    // Claim times as a storage with a coarse clock lists them; long stale and lapse times so
    // the coarse times still count as fresh.
    let t = Timings { stale: Duration::from_secs(90), lapse: Duration::from_secs(120), ..timings() };
    let (hooks, coarse) = slow_folder();
    hooks.coarse.store(true, Ordering::SeqCst);
    let a = dev_with("Anna", "1001", t.clone()).await;
    let b = dev_full("Ben", "1002", t, vec![coarse], false).await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    while chrono::Utc::now().format("%S").to_string().parse::<u32>().unwrap() > 50 {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    a.load("flower_hill.save", 1000);
    a.e.step().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::Playing { .. }), "{:?}", b.world(&w).await.state);
    a.quit();
    a.e.step().await;
    b.e.catch_up().await;
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn sharing_again_with_the_same_crew_continues_its_version() {
    let (_store, a, b, crew, w) = crew_of_two().await;
    // Unchanged in between.
    a.e.stop_sharing(&w).await.unwrap();
    a.e.share_world(&w, &crew).await.unwrap();
    a.sync().await;
    b.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
    // Played on alone in between.
    a.e.stop_sharing(&w).await.unwrap();
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    a.e.share_world(&w, &crew).await.unwrap();
    b.sync().await;
    a.sync().await;
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_creator_upgrades_the_crew_storage_once_per_start_and_retries_after_a_failure() {
    let t = Timings { upgrade_retry: Duration::from_millis(300), ..timings() };
    let (ha, ca) = slow_folder();
    let (hb, cb) = slow_folder();
    let a = dev_full("Anna", "1001", t.clone(), vec![ca.clone()], false).await;
    let b = dev_full("Ben", "1002", t.clone(), vec![cb.clone()], false).await;
    let (_store, mut a, mut b, crew, _w) = crew_of(a, b, 39).await;
    // The creator keeps the token the crew was made with (as for a Cloudflare crew).
    Secrets::File(a._dir.path().join("data").join("secrets.json")).set(&format!("{crew}:cloudflare-token"), "tok").unwrap();
    a.e.catch_up().await;
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 0, "made in this run: already current");
    // The next start checks; the first try fails, the next works after the retry time, then no more.
    ha.upgrade_fails.store(true, Ordering::SeqCst);
    a.restart_with(t.clone(), vec![ca.clone()]).await;
    a.e.catch_up().await;
    a.e.catch_up().await;
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 1);
    tokio::time::sleep(Duration::from_millis(350)).await;
    a.e.catch_up().await;
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 2);
    tokio::time::sleep(Duration::from_millis(350)).await;
    a.e.catch_up().await;
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 2);
    // Members' apps never do.
    b.restart_with(t, vec![cb]).await;
    b.e.catch_up().await;
    assert_eq!(hb.upgrades.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn managers_see_how_full_the_crew_storage_is_and_members_do_not() {
    let t = Timings { storage_every: Duration::from_millis(400), ..timings() };
    let (ha, ca) = slow_folder();
    let (hb, cb) = slow_folder();
    let a = dev_full("Anna", "1001", t.clone(), vec![ca.clone()], false).await;
    let b = dev_full("Ben", "1002", t.clone(), vec![cb.clone()], false).await;
    let (_store, a, mut b, crew, w) = crew_of(a, b, 39).await;
    // a folder: no limit, nothing to show
    a.e.catch_up().await;
    assert_eq!(a.state().await.crews[0].storage, None);
    let usage = StoreUsage { used_bytes: 850_000_000, limit_bytes: 1_000_000_000, worlds: vec![(w.clone(), 800_000_000), ("unnamed".into(), 50_000_000)] };
    *ha.usage.lock().unwrap() = Some(usage.clone());
    *hb.usage.lock().unwrap() = Some(usage);
    tokio::time::sleep(Duration::from_millis(450)).await;
    a.e.catch_up().await;
    b.e.catch_up().await;
    let name = b.world(&w).await.name;
    let s = a.state().await.crews[0].storage.clone().expect("the manager sees the storage use");
    assert_eq!((s.used_bytes, s.limit_bytes), (850_000_000, 1_000_000_000));
    assert_eq!(s.biggest, [WorldUse { name, bytes: 800_000_000 }], "names as the crew sees them; worlds without one are left out");
    assert_eq!(b.state().await.crews[0].storage, None, "members don't");
    assert_eq!(hb.usage_calls.load(Ordering::SeqCst), 0, "a member's app doesn't ask");
    // asked at most every `storage_every`
    let calls = ha.usage_calls.load(Ordering::SeqCst);
    a.e.catch_up().await;
    a.e.catch_up().await;
    assert_eq!(ha.usage_calls.load(Ordering::SeqCst), calls);
    tokio::time::sleep(Duration::from_millis(450)).await;
    a.e.catch_up().await;
    assert_eq!(ha.usage_calls.load(Ordering::SeqCst), calls + 1);
    // Ben becomes a manager: his app shows it too
    a.e.make_manager(&crew, &b.state().await.device).await.unwrap();
    b.restart_with(t.clone(), vec![cb.clone()]).await;
    b.e.catch_up().await;
    assert!(b.state().await.crews[0].storage.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_storage_update_is_shown_to_the_creator_and_can_be_tried_again() {
    let t = timings();
    let (ha, ca) = slow_folder();
    let (_hb, cb) = slow_folder();
    let a = dev_full("Anna", "1001", t.clone(), vec![ca.clone()], false).await;
    let b = dev_full("Ben", "1002", t.clone(), vec![cb.clone()], false).await;
    let (_store, mut a, b, crew, _w) = crew_of(a, b, 39).await;
    Secrets::File(a._dir.path().join("data").join("secrets.json")).set(&format!("{crew}:cloudflare-token"), "tok").unwrap();
    ha.upgrade_fails.store(true, Ordering::SeqCst);
    a.restart_with(t.clone(), vec![ca.clone()]).await;
    a.e.catch_up().await;
    let failed = a.state().await.crews[0].storage_update_failed.clone();
    assert!(matches!(failed, Some(ActionError::Store(StoreError::Rejected))), "{failed:?}");
    assert!(b.state().await.crews[0].storage_update_failed.is_none());
    // "Try again" works at once, without waiting for `upgrade_retry` (an hour here)
    a.e.retry_storage_update(&crew).await.unwrap();
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 2);
    assert!(a.state().await.crews[0].storage_update_failed.is_none());
    // nothing failed: nothing to try
    a.e.retry_storage_update(&crew).await.unwrap();
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_storage_update_that_misses_the_network_is_not_shown_and_is_tried_again_soon() {
    let mut t = timings();
    t.send_retry = Duration::from_millis(50);
    let (ha, ca) = slow_folder();
    let (_hb, cb) = slow_folder();
    let a = dev_full("Anna", "1001", t.clone(), vec![ca.clone()], false).await;
    let b = dev_full("Ben", "1002", t.clone(), vec![cb.clone()], false).await;
    let (_store, mut a, _b, crew, _w) = crew_of(a, b, 39).await;
    Secrets::File(a._dir.path().join("data").join("secrets.json")).set(&format!("{crew}:cloudflare-token"), "tok").unwrap();
    ha.upgrade_network_fails.store(true, Ordering::SeqCst);
    a.restart_with(t.clone(), vec![ca.clone()]).await;
    a.e.catch_up().await;
    // a missed network is no reason to warn the creator for an hour
    assert!(a.state().await.crews[0].storage_update_failed.is_none());
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 1);
    // it is tried again after `send_retry`, not after `upgrade_retry` (an hour here)
    tokio::time::sleep(Duration::from_millis(80)).await;
    a.e.catch_up().await;
    assert_eq!(ha.upgrades.load(Ordering::SeqCst), 2);
    assert!(a.state().await.crews[0].storage_update_failed.is_none());
}

const MIB: usize = 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn a_25_mb_save_reaches_the_other_pc() {
    let (_store, a, b, _crew, w) = crew_of_two().await;
    let big = a.save("flower_hill.save", 2000, &"dirt".repeat(25 * MIB / 4));
    assert!(big.len() > 25 * MIB);
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
    b.sync().await;
    assert!(b.read("flower_hill.2.save").unwrap() == big);
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_save_over_the_limit_shows_too_large_and_is_sent_once_the_limit_allows() {
    let (hooks, slow) = slow_folder();
    let a = dev("Anna", "1001").await;
    let quick = Timings { send_retry: Duration::from_millis(300), ..timings() };
    let b = dev_full("Ben", "1002", quick, vec![slow], false).await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    assert_eq!(b.world(&w).await.slot.as_deref(), Some("flower_hill.2.save"));
    // The crew's storage runs older code that takes 1 MB; Ben's save is 2 MB.
    hooks.limit.store(MIB as u64, Ordering::SeqCst);
    hooks.needs_update.store(true, Ordering::SeqCst);
    let big = b.save("flower_hill.2.save", 2000, &"x".repeat(2 * MIB));
    let tries = hooks.blob_writes.load(Ordering::SeqCst);
    b.sync().await;
    let st = b.world(&w).await.state;
    assert!(
        matches!(&st, WorldState::TooLarge { limit_mib: 1, needs_storage_update: true, updater: Some(n) } if n == "Anna"),
        "{st:?}"
    );
    // Not sent again while the limit stays: only the limit is asked.
    for _ in 0..3 {
        tokio::time::sleep(Duration::from_millis(150)).await;
        b.sync().await;
    }
    assert_eq!(hooks.blob_writes.load(Ordering::SeqCst) - tries, 1);
    assert!(matches!(b.world(&w).await.state, WorldState::TooLarge { .. }));
    // The storage is updated (it takes 200 MB): the save goes on its own at the next check.
    hooks.limit.store(0, Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(350)).await;
    b.sync().await;
    assert!(matches!(b.world(&w).await.state, WorldState::UpToDate), "{:?}", b.world(&w).await.state);
    a.sync().await;
    // (placed next to A's own file: the game wrote that one, not the app)
    let slot = a.world(&w).await.slot.unwrap();
    assert!(a.read(&slot).unwrap() == big);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_storage_shows_on_the_world_and_is_tried_again_later() {
    let (hooks, slow) = slow_folder();
    let t = Timings { send_retry_long: Duration::from_millis(1500), ..timings() };
    let a = dev_full("Anna", "1001", t, vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    *hooks.fail.lock().unwrap() = Some(StoreError::StorageFull);
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    let tries = hooks.blob_writes.load(Ordering::SeqCst);
    let (before, wait) = (chrono::Utc::now(), chrono::Duration::milliseconds(1500));
    a.sync().await;
    let st = a.world(&w).await.state;
    let WorldState::StorageFull { retry_at } = &st else { panic!("{st:?}") };
    let at = chrono::DateTime::parse_from_rfc3339(retry_at).unwrap();
    assert!(at >= before + wait - chrono::Duration::seconds(1) && at <= chrono::Utc::now() + wait, "{retry_at}");
    // the crew stays reachable: B's renaming reaches A
    b.e.rename_world(&w, "Sand pit").await.unwrap();
    a.e.catch_up().await;
    assert_eq!(a.world(&w).await.name, "Sand pit");
    a.sync().await;
    assert_eq!(hooks.blob_writes.load(Ordering::SeqCst) - tries, 1, "tried again before its time");
    // room again: the save goes at the next try
    *hooks.fail.lock().unwrap() = None;
    tokio::time::sleep(Duration::from_millis(1600)).await;
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
    b.sync().await;
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
}

// Each try of a large save into a full storage sends parts and drops them again (rows written,
// limited per day on Cloudflare's free plan): the waits grow.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_storage_is_tried_less_often_the_longer_it_stays_full() {
    let (hooks, slow) = slow_folder();
    let t = Timings { send_retry_long: Duration::from_secs(2), ..timings() };
    let a = dev_full("Anna", "1001", t, vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, _b, _crew, w) = crew_of(a, b, 39).await;
    *hooks.fail.lock().unwrap() = Some(StoreError::StorageFull);
    a.play("flower_hill.save", 2000, "anna-2");
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::StorageFull { .. }));
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let tries = hooks.blob_writes.load(Ordering::SeqCst);
    let before = chrono::Utc::now();
    a.sync().await;
    assert_eq!(hooks.blob_writes.load(Ordering::SeqCst) - tries, 1, "the second try");
    let st = a.world(&w).await.state;
    let WorldState::StorageFull { retry_at } = &st else { panic!("{st:?}") };
    let at = chrono::DateTime::parse_from_rfc3339(retry_at).unwrap();
    // twice the first wait (whole seconds in `retry_at`)
    assert!(at >= before + chrono::Duration::seconds(3), "{retry_at}");
}

#[tokio::test(flavor = "multi_thread")]
async fn another_send_failure_shows_backs_off_and_try_now_sends_it() {
    let (hooks, slow) = slow_folder();
    let t = Timings { send_retry: Duration::from_secs(2), send_retry_long: Duration::from_secs(3600), ..timings() };
    let a = dev_full("Anna", "1001", t, vec![slow], false).await;
    let b = dev("Ben", "1002").await;
    let (_store, a, b, _crew, w) = crew_of(a, b, 39).await;
    *hooks.fail.lock().unwrap() = Some(StoreError::Rejected);
    let anna2 = a.play("flower_hill.save", 2000, "anna-2");
    let at = |st: &WorldState| match st {
        WorldState::SendFailed { problem: SendProblem::Rejected, retry_at } => chrono::DateTime::parse_from_rfc3339(retry_at).unwrap(),
        st => panic!("{st:?}"),
    };
    // The try at `retry_at` (whole seconds) comes `wait` after a failure between `before` and now.
    let between = |at: chrono::DateTime<chrono::FixedOffset>, before: chrono::DateTime<chrono::Utc>, wait: i64| {
        let w = chrono::Duration::seconds(wait);
        assert!(at > before + w - chrono::Duration::seconds(1) && at <= chrono::Utc::now() + w, "{at} {before} {wait}");
    };
    let before = chrono::Utc::now();
    a.sync().await;
    between(at(&a.world(&w).await.state), before, 2);
    // the second failure waits twice as long
    tokio::time::sleep(Duration::from_millis(2100)).await;
    let tries = hooks.blob_writes.load(Ordering::SeqCst);
    let before = chrono::Utc::now();
    a.e.step().await;
    assert_eq!(hooks.blob_writes.load(Ordering::SeqCst) - tries, 1);
    between(at(&a.world(&w).await.state), before, 4);
    // a network failure is told as such
    *hooks.fail.lock().unwrap() = Some(StoreError::Network);
    a.e.send_now(&w).await.unwrap();
    a.sync().await;
    a.sync().await;
    assert!(matches!(a.world(&w).await.state, WorldState::SendFailed { problem: SendProblem::Network, .. }), "{:?}", a.world(&w).await.state);
    // "Try now" once the storage takes it again: sent at the watcher's next round
    *hooks.fail.lock().unwrap() = None;
    a.e.send_now(&w).await.unwrap();
    a.sync().await;
    a.e.step().await;
    assert!(matches!(a.world(&w).await.state, WorldState::UpToDate), "{:?}", a.world(&w).await.state);
    b.sync().await;
    assert_eq!(b.read("flower_hill.2.save").unwrap(), anna2);
    assert!(matches!(a.e.send_now("nope").await, Err(_)));
}
