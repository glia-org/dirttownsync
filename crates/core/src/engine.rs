//! The sync engine (spec §6): implements [`Backend`] on top of the game reader, the local
//! state and any number of crew stores.
//!
//! Two background tasks drive it: the watcher (`Timings::watch`: game process, log tail,
//! saves folder, uploads, claims and their renewal) and the poller (`Timings::poll`: catch
//! up with every crew). Tests call [`Engine::step`] and [`Engine::catch_up`] directly.

use crate::applog;
use crate::folder::FolderConnector;
use crate::game::header::{parse_header, read_header, SaveHeader};
use crate::game::log::{parse_line, LogEvent, LogTail, Session};
use crate::game::slots::{lowest_free_slot, parse_backup, parse_slot, site_title};
use crate::game::steam::{self, Manifest};
use crate::game::{find_account, game_language, process, words, GamePaths};
use crate::local::{CrewRecord, LocalState, LocalWorld, Secrets};
use crate::model::*;
use crate::sync::{self, SeenClaim, Versions};
use crate::util::{fmt_basic, fmt_time, new_id, now, parse_time, sha256_file, sha256_hex};
use async_trait::async_trait;
use chrono::{DateTime, Duration as CDuration, Utc};
use dts_api::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex as StdMutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

/// All timings, injectable so tests run fast.
#[derive(Debug, Clone)]
pub struct Timings {
    /// Game process, log, saves folder, uploads, claims.
    pub watch: Duration,
    /// Catch up with every crew while the window is hidden and the game is closed.
    pub poll: Duration,
    /// Catch up with every crew while the window is visible or the game is running.
    pub poll_active: Duration,
    /// Claim renewal while a shared world is open (its own task, independent of transfers).
    pub renew: Duration,
    /// A claim not renewed for this long (storage clock) stopped responding.
    pub stale: Duration,
    /// A claim not renewed for this long (storage clock) no longer counts.
    pub lapse: Duration,
    /// Member file rewrite.
    pub member_every: Duration,
    /// A changed save is uploaded once its size and time have not changed for this long.
    pub settle: Duration,
    /// A member counts as online while its member file is this fresh.
    pub online: Duration,
    /// A save file missing from the saves folder for this long (or at the first scan) counts as
    /// deleted in the game.
    pub gone: Duration,
    /// A failed upgrade of a crew's storage (the creator's Worker) is tried again after this long.
    pub upgrade_retry: Duration,
    /// How often a manager's app asks how full the crew's storage is.
    pub storage_every: Duration,
    /// A save that could not be sent is tried again after this long, then twice as long each
    /// time up to `send_retry_long`. A save too large for the storage is checked this often
    /// against the storage's limit.
    pub send_retry: Duration,
    /// When the crew's storage is full: how long until the save is tried again, then twice as
    /// long each time up to eight times this (each try of a large save costs the storage writes).
    pub send_retry_long: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Timings {
            watch: Duration::from_secs(2),
            poll: Duration::from_secs(60),
            poll_active: Duration::from_secs(10),
            renew: Duration::from_secs(30),
            stale: Duration::from_secs(120),
            lapse: Duration::from_secs(600),
            member_every: Duration::from_secs(300),
            settle: Duration::from_secs(2),
            online: Duration::from_secs(600),
            gone: Duration::from_secs(30),
            upgrade_retry: Duration::from_secs(3600),
            storage_every: Duration::from_secs(300),
            send_retry: Duration::from_secs(60),
            send_retry_long: Duration::from_secs(600),
        }
    }
}

pub type RunningProbe = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct EngineConfig {
    /// App data folder (`%APPDATA%\Dirt Town Sync\` or `DTS_DATA_DIR`).
    pub data_dir: PathBuf,
    /// The game's account folder; `None` finds the most recently used account.
    pub game_dir: Option<PathBuf>,
    /// `dirttown.log`; `None` = next to the account folder.
    pub log_file: Option<PathBuf>,
    /// Steam's folder; `None` finds it.
    pub steam_dir: Option<PathBuf>,
    pub secrets: Secrets,
    pub timings: Timings,
    pub app_version: String,
    /// `windows`, `linux` or `steamdeck`.
    pub platform: String,
    /// `None` = look for `dirttown.exe`.
    pub game_running: Option<RunningProbe>,
    /// `None` = the system's display language.
    pub system_language: Option<Language>,
}

impl EngineConfig {
    /// What the app uses: `DTS_DATA_DIR`, `DTS_GAME_DIR` and `DTS_STEAM_DIR` override the defaults.
    pub fn from_env(app_version: &str) -> Self {
        let data_dir = crate::local::default_data_dir();
        EngineConfig {
            secrets: Secrets::for_data_dir(&data_dir),
            data_dir,
            game_dir: std::env::var_os("DTS_GAME_DIR").map(PathBuf::from),
            log_file: None,
            steam_dir: steam::steam_dir(),
            timings: Timings::default(),
            app_version: app_version.to_string(),
            platform: if cfg!(windows) { "windows".into() } else { "linux".into() },
            game_running: None,
            system_language: None,
        }
    }
}

fn system_language() -> Language {
    match sys_locale::get_locale() {
        Some(l) if l.to_ascii_lowercase().starts_with("de") => Language::De,
        _ => Language::En,
    }
}

// ---------------------------------------------------------------- engine state

#[derive(Debug, Clone)]
struct SlotInfo {
    size: u64,
    mtime: DateTime<Utc>,
    sha256: String,
    header: Option<SaveHeader>,
    changed_at: Instant,
}

#[derive(Debug, Clone)]
struct BackupInfo {
    slot: String,
    size: u64,
    mtime: DateTime<Utc>,
    sha256: String,
    tick: u64,
    format: u32,
}

#[derive(Default)]
struct CrewCache {
    crew_file: Option<CrewFile>,
    worlds: BTreeMap<String, WorldFile>,
    versions: BTreeMap<String, Versions>,
    names: BTreeMap<String, NameFile>,
    name_paths: BTreeSet<String>,
    choices: BTreeMap<String, Vec<ChoiceFile>>,
    choice_paths: BTreeSet<String>,
    /// Per world: blob sha256 → when the storage wrote it (storage clock).
    blobs: BTreeMap<String, BTreeMap<String, DateTime<Utc>>>,
    claims: BTreeMap<String, SeenClaim>,
    members: BTreeMap<String, (DateTime<Utc>, MemberFile)>,
    stamps: HashMap<String, String>,
    managers: Vec<String>,
    invite_link: Option<String>,
    store_now: Option<(DateTime<Utc>, Instant)>,
    /// When managers and the invite link were last read.
    aux_at: Option<Instant>,
    /// How full the storage is (managers only), and when that was last asked.
    usage: Option<StoreUsage>,
    usage_at: Option<Instant>,
}

impl CrewCache {
    /// The storage's clock, carried forward from the last time it was asked.
    fn now(&self) -> DateTime<Utc> {
        match self.store_now {
            Some((t, at)) => t + CDuration::from_std(at.elapsed()).unwrap_or_default(),
            None => now(),
        }
    }
    fn claims(&self) -> Vec<SeenClaim> {
        self.claims.values().cloned().collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CrewStatus {
    Ok,
    Offline,
    Removed,
    LinkRenewed,
}

struct Crew {
    record: CrewRecord,
    store: Option<Arc<dyn CrewStore>>,
    cache: CrewCache,
    status: CrewStatus,
    member_written: Option<(Instant, String)>,
    /// When to check whether the crew's storage runs older code than this app (`None`: checked).
    upgrade_at: Option<Instant>,
    /// Why the last upgrade of the crew's storage failed (until one works).
    upgrade_error: Option<ActionError>,
}

#[derive(Default)]
struct GameNow {
    paths: Option<GamePaths>,
    library: Option<PathBuf>,
    manifest: Manifest,
    language: Option<Language>,
    mods: Vec<ModRef>,
    mod_facts: Vec<ModFact>,
    running: bool,
    session: Session,
    tail: Option<LogTail>,
    persona: Option<String>,
    install_stamp: Vec<Option<(std::time::SystemTime, u64)>>,
}

#[derive(Debug, Clone)]
struct MyClaim {
    crew: String,
    world: String,
    since: String,
    taken_over_from: Option<String>,
    taken_over_at: Option<Instant>,
}

/// What the renewal task needs to renew this PC's claim without the engine lock.
struct Renewal {
    store: Arc<dyn CrewStore>,
    crew: String,
    file: ClaimFile,
    /// The last successful write (by a round or by the renewal task).
    written: Instant,
    /// The storage's clock when last asked, for `renewed_at`.
    clock: Option<(DateTime<Utc>, Instant)>,
}

#[derive(Debug, Clone)]
enum Pending {
    Waiting { from: String },
    CantPlace { from: String, needs_update: bool },
}

/// A world's save that could not be sent, and when it is tried again (never given up while the
/// save is the world's newest).
#[derive(Debug, Clone)]
struct SendFailure {
    sha: String,
    size: u64,
    error: StoreError,
    /// Failed tries in a row, for the back-off.
    tries: u32,
    next: Instant,
    /// `next` by the clock, for the window.
    retry_at: DateTime<Utc>,
    /// What the storage takes, when the save was too large for it.
    limit: Option<FileLimit>,
}

/// A save read and ready to travel; owns everything the network part needs.
struct UploadJob {
    world: String,
    crew: String,
    store: Arc<dyn CrewStore>,
    parent: Option<String>,
    tick: u64,
    format: u32,
    game: GameFacts,
    mods: Vec<ModFact>,
    device: String,
    player: String,
    hosted: bool,
    sha: String,
    bytes: Vec<u8>,
}

/// A newer version chosen for placing, up to the download.
struct PlaceJob {
    crew: String,
    world: String,
    store: Arc<dyn CrewStore>,
    head: VersionFile,
    main: String,
    target: String,
    overwrite: bool,
    arrived: bool,
    /// The world and its slot as planned; a changed state after the download cancels the placing.
    planned: LocalWorld,
    slot_sha: Option<String>,
    /// `Inner::loads` when the placing was planned.
    loads: u64,
}

struct Inner {
    local: LocalState,
    device: String,
    settings: Settings,
    worlds: Vec<LocalWorld>,
    crews: BTreeMap<String, Crew>,
    game: GameNow,
    slots: BTreeMap<String, SlotInfo>,
    backups: BTreeMap<String, BackupInfo>,
    missing_since: HashMap<String, Instant>,
    /// Slots of worlds whose file has been gone for longer than `Timings::gone`.
    deleted_slots: HashSet<String>,
    scanned: bool,
    notices: Vec<Notice>,
    claim: Option<MyClaim>,
    /// Worlds started since the last watcher round (for "share new games automatically").
    fresh_worlds: Vec<String>,
    pending: HashMap<String, Pending>,
    transfers: HashMap<String, WorldState>,
    last_published: String,
    /// Log events and a game start seen by `refresh_game` since the watcher last took them.
    live: Vec<LogEvent>,
    started: bool,
    /// `save: loaded` lines seen so far (a placing planned before a load is not written).
    loads: u64,
    /// World → its newest save that could not be sent, tried again later (or at once when it
    /// changes, or with `send_now`).
    send_failed: HashMap<String, SendFailure>,
}

impl Inner {
    fn me(&self) -> String {
        self.game
            .persona
            .clone()
            .or_else(|| self.game.paths.as_ref().map(|p| p.account_id.clone()))
            .unwrap_or_else(|| "Player".into())
    }
    fn save_worlds(&self) {
        if let Err(e) = self.local.save_worlds(&self.worlds) {
            applog::error(&format!("could not write worlds.json: {e}"));
        }
    }
    fn world_idx(&self, world: &str) -> Option<usize> {
        self.worlds.iter().position(|w| w.world == world)
    }
    fn attached(&self) -> HashSet<String> {
        let mut s = HashSet::new();
        for w in self.worlds.iter().filter(|w| !w.removed) {
            s.extend(w.slot.clone());
            s.extend(w.superseded_slots.iter().cloned());
        }
        s
    }
    fn facts(&self) -> GameFacts {
        let s = &self.game.session;
        GameFacts {
            version: s.version.clone(),
            build: s.build.clone(),
            steam_build: self.game.manifest.build,
            steam_target_build: self.game.manifest.target_build,
            branch: self.game.manifest.branch.clone(),
            data_stamp: s.data_stamp.clone(),
            language: self.game.language.map(|l| if l == Language::De { "de".into() } else { "en".into() }),
        }
    }
    /// A file was just written to `stem` for `owner`: worlds that still point at the stem from
    /// before (their file was deleted) keep it only for its backups.
    fn take_slot(&mut self, stem: &str, owner: &str) {
        self.deleted_slots.remove(stem);
        self.missing_since.remove(stem);
        for w in self.worlds.iter_mut().filter(|w| w.world != owner && w.slot.as_deref() == Some(stem)) {
            w.slot = None;
            w.gone_slots.push(stem.to_string());
        }
    }
    /// The world's save was deleted in the game (and has not come back).
    fn is_deleted(&self, w: &LocalWorld) -> bool {
        match &w.slot {
            Some(s) => self.deleted_slots.contains(s) && !self.slots.contains_key(s),
            None => !w.gone_slots.is_empty(),
        }
    }
    fn open_slot(&self) -> Option<&String> {
        if self.game.running {
            self.game.session.open_slot.as_ref()
        } else {
            None
        }
    }
    /// Spec §4.3: the game is closed, or it is in the main menu and the slot is not the one it
    /// loaded last.
    fn safe_to_write(&self, slot: &str) -> bool {
        let s = &self.game.session;
        !self.game.running || (s.in_main_menu && s.last_loaded.as_deref() != Some(slot))
    }
    fn existing_files(&self) -> HashSet<String> {
        let mut have: HashSet<String> = self.slots.keys().cloned().collect();
        if let Some(p) = &self.game.paths {
            if let Ok(rd) = std::fs::read_dir(p.saves()) {
                have.extend(rd.flatten().map(|e| e.file_name().to_string_lossy().to_string()));
            }
        }
        have
    }
    fn push_notice(&mut self, kind: NoticeKind, sink: &dyn EventSink) {
        let dup = self.notices.iter().any(|n| serde_json::to_string(&n.kind).ok() == serde_json::to_string(&kind).ok());
        if dup {
            return;
        }
        let n = Notice { id: new_id(), at: fmt_time(now()), kind };
        sink.notice(&n);
        self.notices.insert(0, n);
    }
    fn display_name(&self, w: &LocalWorld, lang: Language) -> (String, bool) {
        match &w.name {
            Some(n) => (n.clone(), w.name_is_suggested),
            None => {
                let first = parse_time(&w.started_at).unwrap_or_else(now);
                (words::suggested_name(lang, &site_title(&w.site), first, !self.crews.is_empty()), true)
            }
        }
    }
    fn language(&self, system: Language) -> Language {
        self.settings.language.unwrap_or(system)
    }
    fn member_name(&self, crew: &Crew, device: &str) -> String {
        if device == self.device {
            return self.me();
        }
        crew.cache.members.get(device).map(|(_, m)| m.name.clone()).unwrap_or_else(|| device.to_string())
    }
    fn main_head(&self, crew: &str, world: &str) -> Option<(String, VersionFile, sync::Newest)> {
        let c = self.crews.get(crew)?;
        let vs = c.cache.versions.get(world)?;
        let choices = c.cache.choices.get(world).map(|v| v.as_slice()).unwrap_or(&[]);
        let n = sync::newest(vs, choices);
        let main = n.main.clone()?;
        Some((main.clone(), vs.get(&main)?.clone(), n))
    }
    fn world_warnings(&self, w: &LocalWorld) -> Vec<Difference> {
        let Some(crew) = &w.crew else { return vec![] };
        match self.main_head(crew, &w.world) {
            Some((_, head, _)) => sync::warnings(&head, &self.facts(), &self.game.mod_facts),
            None => vec![],
        }
    }
}

fn secret_account(crew: &str, kind: StoreKind) -> String {
    let k = match kind {
        StoreKind::Cloudflare => "device-key",
        StoreKind::Folder => "join-code",
        _ => "drive-token",
    };
    format!("{crew}:{k}")
}

/// What tells a member or claim file was rewritten: the storage's time, which may have only
/// second precision, and the size (a release and a renewal in the same second differ in size).
fn stamp(e: &Entry) -> String {
    format!("{} {}", e.written_at, e.size)
}

/// Errors that concern one world's file, not whether the crew can be reached.
fn world_problem(e: &StoreError) -> bool {
    matches!(e, StoreError::TooLarge | StoreError::Rejected | StoreError::NotFound | StoreError::StorageFull)
}

const MIB: u64 = 1024 * 1024;

fn store_action_err(e: StoreError) -> ActionError {
    match e {
        StoreError::Unauthorized | StoreError::Rejected => ActionError::NotAllowed,
        e => ActionError::Store(e),
    }
}

/// Writes `bytes` to `saves\<target>` through a temp file. Without `overwrite` it fails if the
/// target exists.
fn place_file(saves: &Path, target: &str, bytes: &[u8], overwrite: bool) -> std::io::Result<()> {
    let tmp = saves.join(format!(".{target}.dts-tmp"));
    std::fs::write(&tmp, bytes)?;
    let dest = saves.join(target);
    let r = if overwrite {
        std::fs::rename(&tmp, &dest)
    } else {
        match std::fs::hard_link(&tmp, &dest) {
            Ok(()) => std::fs::remove_file(&tmp),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists || dest.exists() => Err(e),
            Err(_) => std::fs::rename(&tmp, &dest),
        }
    };
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r
}

// ---------------------------------------------------------------- engine

pub struct Engine {
    cfg: EngineConfig,
    connectors: Vec<Arc<dyn Connector>>,
    sink: Arc<dyn EventSink>,
    probe: RunningProbe,
    system_language: Language,
    inner: Mutex<Inner>,
    /// The live claim as the renewal task sees it; never held across an await.
    renewal: StdMutex<Option<Renewal>>,
    /// Serialises every write of this PC's claim file.
    claim_io: Mutex<()>,
    snapshot: StdMutex<AppState>,
    tasks: StdMutex<Vec<tokio::task::JoinHandle<()>>>,
    /// The app's window is visible (set by the shell).
    visible: AtomicBool,
    /// The game runs (mirrors the watcher's view, readable without the lock).
    running: AtomicBool,
    /// Wakes the poller for an immediate round.
    poke: tokio::sync::Notify,
    /// The last crew check's summary in the app log (written again only when it changes).
    check_summary: StdMutex<String>,
}

impl Engine {
    /// Loads local state and reconnects to every crew. Call [`Engine::start`] to run the
    /// background tasks.
    pub async fn new(cfg: EngineConfig, connectors: Vec<Arc<dyn Connector>>, sink: Arc<dyn EventSink>) -> Result<Arc<Engine>, String> {
        let local = LocalState::open(&cfg.data_dir).map_err(|e| format!("app data folder {}: {e}", cfg.data_dir.display()))?;
        let device = local.device().map_err(|e| e.to_string())?;
        let mut crews = BTreeMap::new();
        for record in local.crews() {
            crews.insert(
                record.address.crew.clone(),
                Crew { record, store: None, cache: CrewCache::default(), status: CrewStatus::Offline, member_written: None, upgrade_at: Some(Instant::now()), upgrade_error: None },
            );
        }
        let inner = Inner {
            settings: local.settings(),
            worlds: local.worlds(),
            local,
            device,
            crews,
            game: GameNow::default(),
            slots: BTreeMap::new(),
            backups: BTreeMap::new(),
            missing_since: HashMap::new(),
            deleted_slots: HashSet::new(),
            scanned: false,
            notices: Vec::new(),
            claim: None,
            fresh_worlds: Vec::new(),
            pending: HashMap::new(),
            transfers: HashMap::new(),
            last_published: String::new(),
            live: Vec::new(),
            started: false,
            loads: 0,
            send_failed: HashMap::new(),
        };
        let mut inner = inner;
        // The claim this PC held when the app last ran: renewed if the world is still open,
        // released at the first round otherwise (friends don't wait for it to lapse).
        if let Some((crew, world, since, taken_over_from)) = inner.local.claims() {
            if inner.crews.contains_key(&crew) {
                inner.claim = Some(MyClaim { crew, world, since, taken_over_from, taken_over_at: None });
            }
        }
        let probe = cfg.game_running.clone().unwrap_or_else(|| Arc::new(process::game_running));
        let system_language = cfg.system_language.unwrap_or_else(system_language);
        let e = Arc::new(Engine {
            cfg,
            connectors,
            sink,
            probe,
            system_language,
            inner: Mutex::new(inner),
            renewal: StdMutex::new(None),
            claim_io: Mutex::new(()),
            snapshot: StdMutex::new(AppState::default()),
            tasks: StdMutex::new(Vec::new()),
            visible: AtomicBool::new(false),
            running: AtomicBool::new(false),
            poke: tokio::sync::Notify::new(),
            check_summary: StdMutex::new(String::new()),
        });
        {
            let mut g = e.inner.lock().await;
            let ids: Vec<String> = g.crews.keys().cloned().collect();
            for id in ids {
                e.connect(&mut g, &id).await;
            }
            e.refresh_game(&mut g);
            let build = g.game.manifest.build.map(|b| b.to_string()).unwrap_or_else(|| "not known".into());
            let game = match (&g.game.paths, g.game.session.version.as_ref()) {
                (Some(_), Some(v)) => format!("Dirt Town {v} found, Steam build {build}"),
                (Some(_), None) => format!("Dirt Town found, Steam build {build}"),
                (None, _) => "Dirt Town not found".to_string(),
            };
            applog::info(&format!("engine started: {} crews, {} worlds; {game}", g.crews.len(), g.worlds.len()));
            e.publish(&mut g);
        }
        Ok(e)
    }

    /// The device ID of this PC.
    pub async fn device(&self) -> String {
        self.inner.lock().await.device.clone()
    }

    /// Starts the watcher and the poller. They stop when the engine is dropped or on [`Engine::stop`].
    pub fn start(self: &Arc<Self>) {
        let mut tasks = self.tasks.lock().unwrap();
        let weak: Weak<Engine> = Arc::downgrade(self);
        let watch = self.cfg.timings.watch;
        tasks.push(tokio::spawn(async move {
            loop {
                let Some(e) = weak.upgrade() else { break };
                e.step().await;
                drop(e);
                tokio::time::sleep(watch).await;
            }
        }));
        let weak: Weak<Engine> = Arc::downgrade(self);
        tasks.push(tokio::spawn(async move {
            loop {
                let Some(e) = weak.upgrade() else { break };
                // A panic in one round must not end the poller.
                let round = e.clone();
                let _ = tokio::spawn(async move { round.catch_up().await }).await;
                let t = &e.cfg.timings;
                let wait = if e.visible.load(Ordering::SeqCst) || e.running.load(Ordering::SeqCst) { t.poll_active } else { t.poll };
                let poke = e.clone();
                drop(e);
                tokio::select! {
                    _ = tokio::time::sleep(wait) => {}
                    _ = poke.poke.notified() => {}
                }
            }
        }));
        // The claim is renewed on its own: not behind a transfer, a poll or the engine lock.
        let weak: Weak<Engine> = Arc::downgrade(self);
        tasks.push(tokio::spawn(async move {
            loop {
                let Some(e) = weak.upgrade() else { break };
                e.renew_claim().await;
                let tick = (e.cfg.timings.renew / 4).max(Duration::from_millis(10));
                drop(e);
                tokio::time::sleep(tick).await;
            }
        }));
    }

    pub fn stop(&self) {
        for t in self.tasks.lock().unwrap().drain(..) {
            t.abort();
        }
    }

    fn connector(&self, kind: StoreKind) -> Option<&Arc<dyn Connector>> {
        self.connectors.iter().find(|c| c.kind() == kind)
    }

    async fn connect(&self, g: &mut Inner, crew: &str) -> bool {
        let device = g.device.clone();
        let Some(c) = g.crews.get(crew) else { return false };
        if c.store.is_some() {
            return true;
        }
        if matches!(c.status, CrewStatus::Removed | CrewStatus::LinkRenewed) {
            return false;
        }
        let address = c.record.address.clone();
        let secret = self.cfg.secrets.get(&secret_account(crew, address.kind)).unwrap_or_default();
        let Some(conn) = self.connector(address.kind) else { return false };
        match conn.reconnect(&address, &secret, &device).await {
            Ok(store) => {
                let c = g.crews.get_mut(crew).unwrap();
                c.store = Some(store);
                c.status = CrewStatus::Ok;
                applog::info(&format!("crew {crew}: connected ({:?})", address.kind));
                true
            }
            Err(ActionError::Store(e)) => {
                self.store_failed(g, crew, e);
                false
            }
            Err(_) => false,
        }
    }

    fn store_failed(&self, g: &mut Inner, crew: &str, e: StoreError) {
        let Some(c) = g.crews.get_mut(crew) else { return };
        match e {
            StoreError::Removed => {
                if c.status != CrewStatus::Removed {
                    applog::warn(&format!("crew {crew}: this PC was removed from the crew"));
                    c.status = CrewStatus::Removed;
                    c.store = None;
                    g.push_notice(NoticeKind::Removed { crew: crew.to_string() }, &*self.sink);
                }
            }
            StoreError::LinkRenewed => {
                if c.status != CrewStatus::LinkRenewed {
                    applog::warn(&format!("crew {crew}: the invite link was renewed; this PC must join again"));
                    c.status = CrewStatus::LinkRenewed;
                    c.store = None;
                    g.push_notice(NoticeKind::LinkRenewed { crew: crew.to_string() }, &*self.sink);
                }
            }
            e => {
                if c.status != CrewStatus::Offline {
                    applog::warn(&format!("crew {crew}: storage not reachable ({e})"));
                }
                c.status = CrewStatus::Offline
            }
        }
    }

    fn store_of(g: &Inner, crew: &str) -> Option<Arc<dyn CrewStore>> {
        g.crews.get(crew).filter(|c| c.status == CrewStatus::Ok).and_then(|c| c.store.clone())
    }

    // ------------------------------------------------------------ game side

    /// Reads the game's state: process, log, saves, backups. Live log events and a game start
    /// are kept in `g.live` and `g.started` for the watcher, whichever round read them.
    fn refresh_game(&self, g: &mut Inner) {
        let (live, started) = self.read_game(g);
        g.live.extend(live);
        g.started |= started;
    }

    fn read_game(&self, g: &mut Inner) -> (Vec<LogEvent>, bool) {
        if g.game.paths.is_none() {
            let found = find_account(self.cfg.game_dir.as_deref()).filter(|p| p.account_dir.is_dir());
            if let Some(mut p) = found {
                if let Some(l) = &self.cfg.log_file {
                    p.log = l.clone();
                }
                g.game.tail = Some(LogTail::new(p.log.clone()));
                g.game.paths = Some(p);
                self.refresh_installation(g);
            }
        }
        if g.game.paths.is_none() {
            return (vec![], false);
        }
        let mut live = Vec::new();
        let mut started = false;
        let running = (self.probe)();
        if running != g.game.running {
            g.game.running = running;
            self.running.store(running, Ordering::SeqCst);
            self.poke.notify_one();
            applog::info(if running { "game started" } else { "game closed" });
            if running {
                started = true;
            } else {
                g.game.session.apply(&LogEvent::Quit);
                live.push(LogEvent::Quit);
            }
            self.refresh_installation(g);
        }
        let primed = g.scanned;
        if let Some(tail) = g.game.tail.as_mut() {
            let r = tail.read();
            if r.restarted {
                g.game.session.new_run();
            }
            for line in r.lines {
                if let Some(ev) = parse_line(&line) {
                    g.game.session.apply(&ev);
                    if let LogEvent::Loaded { slot, tick } = &ev {
                        g.loads += 1;
                        if primed {
                            applog::info(&format!("game loaded {slot} at tick {tick}"));
                        }
                    }
                    if primed {
                        live.push(ev);
                    }
                }
            }
        }
        if self.install_stamp(g) != g.game.install_stamp {
            self.refresh_installation(g);
        }
        self.scan(g);
        (live, started)
    }

    /// Steam build, game language, mods, Steam name: at start and when the game starts or stops.
    fn refresh_installation(&self, g: &mut Inner) {
        let Some(p) = g.game.paths.clone() else { return };
        let steam_dir = self.cfg.steam_dir.clone();
        g.game.library = steam_dir.as_deref().and_then(steam::game_library);
        g.game.manifest = g.game.library.as_deref().map(steam::read_manifest).unwrap_or_default();
        g.game.language = game_language(&p.settings());
        g.game.mods = steam::scan_mods(Some(&p.mods()), g.game.library.as_deref());
        let lib = g.game.library.clone();
        g.game.mod_facts = g
            .game
            .mods
            .iter()
            .map(|m| ModFact::from_ref(m, m.workshop_item.and_then(|i| lib.as_deref().and_then(|l| steam::workshop_updated(l, i)))))
            .collect();
        if let (Some(steam), Some(acc)) = (steam_dir.as_deref(), p.account_number()) {
            g.game.persona = steam::read_persona_name(steam, acc);
        }
        g.game.install_stamp = self.install_stamp(g);
    }

    /// Modification times of the files `refresh_installation` reads (a cheap check per round).
    fn install_stamp(&self, g: &Inner) -> Vec<Option<(std::time::SystemTime, u64)>> {
        let Some(p) = &g.game.paths else { return vec![] };
        steam::watched(Some(&p.mods()), g.game.library.as_deref())
            .iter()
            .map(|f| std::fs::metadata(f).ok().map(|m| (m.modified().unwrap_or(std::time::UNIX_EPOCH), m.len())))
            .collect()
    }

    fn scan(&self, g: &mut Inner) {
        let Some(paths) = g.game.paths.clone() else { return };
        let mut slots = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(paths.saves()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if parse_slot(&name).is_none() {
                    continue;
                }
                let Ok(meta) = e.metadata() else { continue };
                let (size, mtime) = (meta.len(), crate::util::mtime(&meta));
                let info = match g.slots.remove(&name) {
                    Some(p) if p.size == size && p.mtime == mtime => p,
                    _ => SlotInfo {
                        size,
                        mtime,
                        sha256: sha256_file(&e.path()).unwrap_or_default(),
                        header: read_header(&e.path()),
                        changed_at: Instant::now(),
                    },
                };
                slots.insert(name, info);
            }
        }
        g.slots = slots;
        let mut backups = BTreeMap::new();
        if let Ok(rd) = std::fs::read_dir(paths.backups()) {
            for e in rd.flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                let Some(b) = parse_backup(&name) else { continue };
                let Ok(meta) = e.metadata() else { continue };
                let (size, mtime) = (meta.len(), crate::util::mtime(&meta));
                let info = match g.backups.remove(&name) {
                    Some(p) if p.size == size && p.mtime == mtime => p,
                    _ => {
                        let Some(h) = read_header(&e.path()) else { continue };
                        BackupInfo { slot: b.slot, size, mtime, sha256: sha256_file(&e.path()).unwrap_or_default(), tick: h.tick as u64, format: h.format }
                    }
                };
                backups.insert(name, info);
            }
        }
        g.backups = backups;
        self.reconcile(g);
    }

    /// Matches slots with worlds; new slots become new worlds (spec §6.7).
    fn reconcile(&self, g: &mut Inner) {
        let initial = !g.scanned;
        g.scanned = true;
        let mut changed = false;
        // Worlds whose save is gone: they stay listed as deleted in the game.
        let present: HashSet<String> = g.slots.keys().cloned().collect();
        for w in g.worlds.iter().filter(|w| !w.removed) {
            if let Some(s) = &w.slot {
                if present.contains(s) {
                    g.missing_since.remove(s);
                } else {
                    g.missing_since.entry(s.clone()).or_insert_with(Instant::now);
                }
            }
        }
        let gone_after = self.cfg.timings.gone;
        for (s, t) in &g.missing_since {
            if t.elapsed() > gone_after || initial {
                g.deleted_slots.insert(s.clone());
            }
        }
        // A deleted world's file is back: the same content brings the world back, anything
        // else is another save that took the name.
        for i in 0..g.worlds.len() {
            let w = &g.worlds[i];
            let Some(stem) = w.slot.clone().filter(|s| g.deleted_slots.contains(s) && present.contains(s)) else { continue };
            let sha = &g.slots[&stem].sha256;
            let in_crew = w.crew.as_ref().and_then(|c| g.crews.get(c)).and_then(|c| c.cache.versions.get(&w.world)).is_some_and(|vs| vs.values().any(|v| v.sha256 == *sha));
            let other_holder = g.worlds.iter().any(|o| o.world != w.world && !o.removed && o.slot.as_ref() == Some(&stem));
            if (*sha == w.last_sha256 || in_crew) && !other_holder {
                continue;
            }
            let w = &mut g.worlds[i];
            w.slot = None;
            w.gone_slots.push(stem);
            changed = true;
        }
        let kept: HashSet<String> = g.worlds.iter().filter(|w| !w.removed).filter_map(|w| w.slot.clone()).collect();
        g.deleted_slots.retain(|s| kept.contains(s) && !present.contains(s));
        g.missing_since.retain(|s, _| kept.contains(s));
        // Private worlds follow their slot's content.
        for w in g.worlds.iter_mut().filter(|w| w.crew.is_none()) {
            if let Some(info) = w.slot.as_ref().and_then(|s| g.slots.get(s)) {
                if info.sha256 != w.last_sha256 {
                    w.last_sha256 = info.sha256.clone();
                    changed = true;
                }
            }
        }
        let attached = g.attached();
        let mut fresh: Vec<(String, SlotInfo)> =
            g.slots.iter().filter(|(f, i)| !attached.contains(*f) && i.header.is_some()).map(|(f, i)| (f.clone(), i.clone())).collect();
        fresh.sort_by_key(|(_, i)| i.mtime);
        for (file, info) in fresh {
            let site = parse_slot(&file).unwrap().site;
            // The same content as a world known here or in a crew is that world (spec §6.3).
            if let Some(w) = g.worlds.iter_mut().find(|w| !w.removed && w.last_sha256 == info.sha256 && w.slot.as_ref().is_none_or(|s| !present.contains(s))) {
                w.slot = Some(file.clone());
                w.slot_created_by_app = false;
                changed = true;
                continue;
            }
            let in_crew = g.crews.iter().find_map(|(cid, c)| {
                c.cache.versions.iter().find_map(|(wid, vs)| {
                    vs.iter().find(|(_, v)| v.sha256 == info.sha256).map(|(p, _)| (cid.clone(), wid.clone(), p.clone()))
                })
            });
            if let Some((crew, world, path)) = in_crew {
                if !g.worlds.iter().any(|w| w.world == world) {
                    let started_at = g.crews[&crew].cache.worlds.get(&world).map(|f| f.created_at.clone()).unwrap_or_else(|| fmt_time(info.mtime));
                    g.worlds.push(LocalWorld {
                        world,
                        crew: Some(crew),
                        site,
                        slot: Some(file),
                        slot_created_by_app: false,
                        name: None,
                        name_is_suggested: false,
                        started_at,
                        last_sha256: info.sha256.clone(),
                        last_version: Some(path),
                        copy_of: None,
                        superseded_slots: vec![],
                        gone_slots: vec![],
                        removed: false,
                        was_shared: false,
                        unshared_from: None,
                    });
                    changed = true;
                    continue;
                }
            }
            let first = g.backups.values().filter(|b| b.slot == file).map(|b| b.mtime).chain([info.mtime]).min().unwrap();
            let world = LocalWorld {
                world: new_id(),
                crew: None,
                site: site.clone(),
                slot: Some(file.clone()),
                slot_created_by_app: false,
                name: None,
                name_is_suggested: true,
                started_at: fmt_time(first),
                last_sha256: info.sha256.clone(),
                last_version: None,
                copy_of: None,
                superseded_slots: vec![],
                gone_slots: vec![],
                removed: false,
                was_shared: false,
                unshared_from: None,
            };
            if !initial {
                let earlier = g
                    .worlds
                    .iter()
                    .filter(|w| w.site == site && !w.removed)
                    .max_by_key(|w| w.slot.as_ref().and_then(|s| g.slots.get(s)).map(|i| i.mtime))
                    .map(|w| w.world.clone());
                if g.worlds.iter().any(|w| w.site == site && !w.removed) {
                    g.push_notice(NoticeKind::NewGameStarted { world: world.world.clone(), earlier_world: earlier }, &*self.sink);
                }
            }
            if !initial {
                g.fresh_worlds.push(world.world.clone());
            }
            g.worlds.push(world);
            changed = true;
        }
        if changed {
            g.save_worlds();
        }
    }

    /// One watcher round: game state, uploads, claims, waiting placements. Transfers run without
    /// the engine lock.
    pub async fn step(&self) {
        {
            let mut g = self.inner.lock().await;
            self.refresh_game(&mut g);
            let live = std::mem::take(&mut g.live);
            let started = std::mem::take(&mut g.started);
            // Share new games automatically (setting), with the first crew that is reachable;
            // while none is, the new games wait for one.
            let fresh = std::mem::take(&mut g.fresh_worlds);
            if g.settings.share_new_automatically {
                match g.crews.iter().find(|(_, c)| c.status == CrewStatus::Ok).map(|(id, _)| id.clone()) {
                    Some(crew) => {
                        for w in fresh {
                            let _ = self.share_locked(&mut g, &w, &crew).await;
                        }
                    }
                    None if !g.crews.is_empty() => g.fresh_worlds = fresh,
                    None => {}
                }
            }
            // Mod and game version warnings (amendments).
            let mut warn: Vec<String> = Vec::new();
            if started {
                warn.extend(g.worlds.iter().filter(|w| w.crew.is_some() && !g.world_warnings(w).is_empty()).map(|w| w.world.clone()));
            }
            for ev in &live {
                if let LogEvent::Loaded { slot, .. } = ev {
                    if let Some(w) = g.worlds.iter().find(|w| w.slot.as_ref() == Some(slot) && w.crew.is_some()) {
                        if !g.world_warnings(w).is_empty() {
                            warn.push(w.world.clone());
                        }
                    }
                }
            }
            for w in warn {
                g.push_notice(NoticeKind::ModWarning { world: w }, &*self.sink);
            }
            // This PC's game facts changed: tell the crew now, not at the next poll.
            let ids: Vec<String> = g.crews.keys().cloned().collect();
            for id in ids {
                if Self::store_of(&g, &id).is_none() {
                    continue;
                }
                let key = serde_json::to_string(&(&g.facts(), &g.game.mod_facts, g.me())).unwrap_or_default();
                if g.crews[&id].member_written.as_ref().is_some_and(|(_, k)| *k != key) {
                    self.write_member(&mut g, &id, true).await;
                }
            }
        }
        self.upload_changed().await;
        let waiting: Vec<(String, String)> = {
            let mut g = self.inner.lock().await;
            self.update_claim(&mut g).await;
            g.pending
                .keys()
                .filter_map(|w| g.worlds.iter().find(|x| x.world == *w).and_then(|x| x.crew.clone().map(|c| (c, w.clone()))))
                .collect()
        };
        for (crew, world) in waiting {
            self.place_world_unlocked(&crew, &world).await;
        }
        let mut g = self.inner.lock().await;
        self.publish(&mut g);
    }

    // ------------------------------------------------------------ uploads

    /// Uploads every changed save of a shared world. The engine lock is held only to decide and to
    /// record the result, not while the bytes travel.
    async fn upload_changed(&self) {
        let mut i = 0;
        loop {
            let mut g = self.inner.lock().await;
            if i >= g.worlds.len() {
                return;
            }
            let idx = i;
            i += 1;
            let w = &g.worlds[idx];
            let (Some(crew), Some(slot)) = (w.crew.clone(), w.slot.clone()) else { continue };
            let Some(info) = g.slots.get(&slot) else { continue };
            if info.sha256 == w.last_sha256 || info.header.is_none() || info.changed_at.elapsed() < self.cfg.timings.settle {
                continue;
            }
            // Not before the crew was read once since the start: its versions decide below.
            if Self::store_of(&g, &crew).is_none() || g.crews[&crew].cache.store_now.is_none() {
                continue;
            }
            // A save that could not be sent waits for its next try; one too large for the
            // storage is tried once the storage's limit allows it.
            if let Some(f) = g.send_failed.get(&w.world).filter(|f| f.sha == info.sha256) {
                if f.next > Instant::now() {
                    continue;
                }
                if f.error == StoreError::TooLarge {
                    let (world, size, store) = (w.world.clone(), f.size, Self::store_of(&g, &crew).unwrap());
                    drop(g);
                    let limit = store.file_limit().await;
                    let mut g = self.inner.lock().await;
                    match limit {
                        Ok(l) if l.max >= size => {
                            applog::info(&format!("world {world}: the crew's storage takes {} MB now; sending the save", l.max / MIB));
                            g.send_failed.remove(&world);
                            i -= 1; // this world again, now to send it
                        }
                        r => {
                            let next = self.cfg.timings.send_retry;
                            if let Some(f) = g.send_failed.get_mut(&world) {
                                f.next = Instant::now() + next;
                                f.retry_at = now() + CDuration::from_std(next).unwrap_or_default();
                                if let Ok(l) = r {
                                    f.limit = Some(l);
                                }
                            }
                            self.publish(&mut g);
                        }
                    }
                    continue;
                }
            }
            let known = g.crews[&crew]
                .cache
                .versions
                .get(&w.world)
                .and_then(|vs| vs.iter().find(|(_, v)| v.sha256 == info.sha256).map(|(p, _)| p.clone()));
            if let Some(p) = known {
                let sha = info.sha256.clone();
                let w = &mut g.worlds[idx];
                w.last_version = Some(p);
                w.last_sha256 = sha;
                g.save_worlds();
                continue;
            }
            // A new game under the shared world's file name (its play time starts again) is
            // another save that took the name, never the next version (spec: deleted in the game).
            let w = &g.worlds[idx];
            let last_tick = w.last_version.as_ref().and_then(|lv| g.crews.get(&crew)?.cache.versions.get(&w.world)?.get(lv)).map(|v| v.tick);
            if let (Some(last), Some(tick)) = (last_tick, g.slots.get(&slot).and_then(|i| i.header.as_ref()).map(|h| h.tick as u64)) {
                if tick < last {
                    let w = &mut g.worlds[idx];
                    w.slot = None;
                    w.gone_slots.push(slot);
                    g.save_worlds();
                    self.reconcile(&mut g);
                    self.publish(&mut g);
                    continue;
                }
            }
            let job = match self.upload_prepare(&mut g, idx) {
                Ok(Some(job)) => job,
                Ok(None) => continue,
                Err(e) => {
                    self.store_failed(&mut g, &crew, e);
                    continue;
                }
            };
            drop(g);
            let r = Self::upload_run(&job).await;
            // Too large: what the storage takes, for the window (before the lock).
            let limit = match &r {
                Err(StoreError::TooLarge) => job.store.file_limit().await.ok(),
                _ => None,
            };
            let mut g = self.inner.lock().await;
            let (world, sha) = (job.world.clone(), job.sha.clone());
            let (crew_id, tick, size) = (job.crew.clone(), job.tick, job.bytes.len());
            match self.upload_finish(&mut g, job, r) {
                Ok(()) => {
                    applog::info(&format!("sent world {world} to crew {crew_id}: tick {tick}, {} KB", size / 1024));
                    if g.send_failed.remove(&world).is_some() {
                        applog::info(&format!("world {world}: the save that could not be sent is in the crew now"));
                    }
                }
                Err(e @ (StoreError::Removed | StoreError::LinkRenewed)) => self.store_failed(&mut g, &crew, e),
                // A problem of this save (too large, refused, no room), not of the crew: the crew
                // stays reachable for every other world. Either way the save is tried again later.
                Err(e) => {
                    self.send_failed(&mut g, &world, sha, size as u64, e.clone(), limit);
                    if !world_problem(&e) {
                        self.store_failed(&mut g, &crew, e)
                    }
                }
            }
            self.publish(&mut g);
        }
    }

    /// Records that the world's save `sha` could not be sent, and when to try again: a full
    /// storage after `send_retry_long`, doubled with each failure up to eight times that; a save
    /// too large after `send_retry` (checked against the limit); anything else after
    /// `send_retry`, doubled with each failure up to `send_retry_long`.
    /// Logged when the reason is new for this save.
    fn send_failed(&self, g: &mut Inner, world: &str, sha: String, size: u64, error: StoreError, limit: Option<FileLimit>) {
        let t = &self.cfg.timings;
        let prev = g.send_failed.get(world).filter(|f| f.sha == sha);
        let tries = prev.map_or(0, |f| f.tries).saturating_add(1);
        let wait = match error {
            StoreError::StorageFull => t.send_retry_long.saturating_mul(1 << (tries - 1).min(3)),
            StoreError::TooLarge => t.send_retry,
            _ => t.send_retry.saturating_mul(1 << (tries - 1).min(10)).min(t.send_retry_long.max(t.send_retry)),
        };
        if prev.is_none_or(|f| f.error != error) {
            let what = match (&error, limit) {
                (StoreError::TooLarge, Some(l)) => format!(
                    "too large ({} MB, the crew's storage takes {} MB{})",
                    size / MIB,
                    l.max / MIB,
                    if l.needs_update { " until it is updated" } else { "" }
                ),
                (e, _) => e.to_string(),
            };
            applog::warn(&format!("could not send world {world} ({} KB): {what}; trying again in {} s", size / 1024, wait.as_secs()));
        }
        let limit = limit.or(prev.and_then(|f| f.limit));
        let f = SendFailure { sha, size, error, tries, next: Instant::now() + wait, retry_at: now() + CDuration::from_std(wait).unwrap_or_default(), limit };
        g.send_failed.insert(world.to_string(), f);
    }

    /// Reads the world's slot and marks the world as sending. `None`: nothing to do.
    fn upload_prepare(&self, g: &mut Inner, idx: usize) -> Result<Option<UploadJob>, StoreError> {
        let w = g.worlds[idx].clone();
        let (Some(crew), Some(slot), Some(paths)) = (w.crew.clone(), w.slot.clone(), g.game.paths.clone()) else { return Ok(None) };
        if g.transfers.contains_key(&w.world) {
            return Ok(None); // another round is moving this world already
        }
        let store = Self::store_of(g, &crew).ok_or(StoreError::Network)?;
        // The game may be writing the file: try again next round (not the crew's fault).
        let Ok(bytes) = std::fs::read(paths.saves().join(&slot)) else { return Ok(None) };
        let Some(h) = parse_header(&bytes) else { return Ok(None) };
        let sha = sha256_hex(&bytes);
        g.transfers.insert(w.world.clone(), WorldState::Sending { fraction: 0.0 });
        self.publish(g);
        Ok(Some(UploadJob {
            world: w.world.clone(),
            crew,
            store,
            parent: w.last_version.clone(),
            tick: h.tick as u64,
            format: h.format,
            game: g.facts(),
            mods: g.game.mod_facts.clone(),
            device: g.device.clone(),
            player: g.me(),
            hosted: g.game.session.hosting,
            sha,
            bytes,
        }))
    }

    /// The network part of an upload; needs no engine state.
    async fn upload_run(job: &UploadJob) -> Result<(String, VersionFile), StoreError> {
        // The clock first, so the version file follows its blob without another round trip.
        let uploaded_at = job.store.now().await?;
        match job.store.write_new(&blob_path(&job.world, &job.sha), &job.bytes).await {
            Ok(()) | Err(StoreError::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
        let v = VersionFile {
            world: job.world.clone(),
            parent: job.parent.clone(),
            sha256: job.sha.clone(),
            size: job.bytes.len() as u64,
            tick: job.tick,
            format: job.format,
            game: job.game.clone(),
            mods: job.mods.clone(),
            device: job.device.clone(),
            player: job.player.clone(),
            with: None,
            uploaded_at,
            hosted: job.hosted,
        };
        let path = version_path(&job.world, v.tick, &job.device, &job.sha);
        match job.store.write_new(&path, &serde_json::to_vec_pretty(&v).unwrap()).await {
            Ok(()) | Err(StoreError::AlreadyExists) => {}
            Err(e) => return Err(e),
        }
        Ok((path, v))
    }

    fn upload_finish(&self, g: &mut Inner, job: UploadJob, r: Result<(String, VersionFile), StoreError>) -> Result<(), StoreError> {
        g.transfers.remove(&job.world);
        let (path, v) = r?;
        let Some(c) = g.crews.get_mut(&job.crew) else { return Ok(()) };
        c.cache.versions.entry(job.world.clone()).or_default().insert(path.clone(), v);
        let at = c.cache.now();
        c.cache.blobs.entry(job.world.clone()).or_default().entry(job.sha.clone()).or_insert(at);
        // The world may have been unshared or removed while the bytes travelled.
        if let Some(idx) = g.world_idx(&job.world).filter(|i| g.worlds[*i].crew.as_deref() == Some(job.crew.as_str())) {
            let lw = &mut g.worlds[idx];
            lw.last_version = Some(path);
            lw.last_sha256 = job.sha;
            g.save_worlds();
        }
        Ok(())
    }

    /// Uploads the world's slot as a new version (spec §6.2), holding the lock throughout (for
    /// actions; the watcher uses `upload_changed`).
    async fn upload(&self, g: &mut Inner, idx: usize) -> Result<(), StoreError> {
        let Some(job) = self.upload_prepare(g, idx)? else { return Ok(()) };
        let r = Self::upload_run(&job).await;
        self.upload_finish(g, job, r)
    }

    // ------------------------------------------------------------ claims (spec §6.4)

    fn desired_claim(&self, g: &Inner) -> Option<(String, String)> {
        let held = |crew: &str, world: &str| g.claim.as_ref().is_some_and(|c| c.crew == crew && c.world == world);
        if let Some(slot) = g.open_slot() {
            if let Some(w) = g.worlds.iter().find(|w| w.slot.as_ref() == Some(slot)) {
                if let Some(crew) = &w.crew {
                    // A claim already held stays while the crew is briefly unreachable.
                    if Self::store_of(g, crew).is_some() || held(crew, &w.world) {
                        return Some((crew.clone(), w.world.clone()));
                    }
                }
            }
            return None;
        }
        let c = g.claim.as_ref()?;
        // The world was left, but its last save is not in the crew yet: keep the claim until it
        // is (spec §6.4: upload the last version, then release).
        if let Some(w) = g.worlds.iter().find(|w| w.world == c.world && w.crew.as_deref() == Some(c.crew.as_str())) {
            let sending = matches!(g.transfers.get(&w.world), Some(WorldState::Sending { .. }));
            let unsent = w.slot.as_ref().and_then(|s| g.slots.get(s)).is_some_and(|i| {
                // A save the storage refuses (too large, no room) doesn't hold the claim; one that
                // waits for the connection does.
                i.sha256 != w.last_sha256
                    && i.header.is_some()
                    && g.send_failed.get(&w.world).is_none_or(|f| f.sha != i.sha256 || !world_problem(&f.error))
            });
            if sending || unsent {
                return Some((c.crew.clone(), c.world.clone()));
            }
        }
        // A world taken over stays claimed for a while even before the game opens it.
        let lapse = self.cfg.timings.lapse;
        c.taken_over_at.filter(|t| t.elapsed() < lapse).map(|_| (c.crew.clone(), c.world.clone()))
    }

    async fn write_claim(&self, g: &mut Inner, crew: &str, file: &ClaimFile) -> Result<(), StoreError> {
        let store = Self::store_of(g, crew).ok_or(StoreError::Network)?;
        {
            let _io = self.claim_io.lock().await;
            store.write_own(&baton_path(&g.device), &serde_json::to_vec_pretty(file).unwrap()).await?;
        }
        let c = g.crews.get_mut(crew).unwrap();
        let written_at = c.cache.now();
        c.cache.claims.insert(file.device.clone(), SeenClaim { claim: file.clone(), written_at });
        c.cache.stamps.remove(&baton_path(&file.device));
        Ok(())
    }

    /// Points the renewal task at the claim in `g.claim` (or at nothing).
    fn sync_renewal(&self, g: &Inner) {
        let mut slot = self.renewal.lock().unwrap();
        let Some(c) = &g.claim else { return *slot = None };
        let (Some(store), Some(crew)) = (Self::store_of(g, &c.crew), g.crews.get(&c.crew)) else { return *slot = None };
        let same = |r: &Renewal| r.crew == c.crew && r.file.world.as_deref() == Some(&c.world) && r.file.since == c.since;
        let written = slot.as_ref().filter(|r| same(r)).map(|r| r.written).unwrap_or_else(Instant::now);
        let file = ClaimFile {
            device: g.device.clone(),
            world: Some(c.world.clone()),
            since: c.since.clone(),
            renewed_at: String::new(),
            taken_over_from: c.taken_over_from.clone(),
        };
        *slot = Some(Renewal { store, crew: c.crew.clone(), file, written, clock: crew.cache.store_now });
    }

    /// Writes the claim again when `renew` has passed since the last write. Takes no engine lock
    /// for the network call.
    async fn renew_claim(&self) {
        let _io = self.claim_io.lock().await;
        let (store, crew, file) = {
            let slot = self.renewal.lock().unwrap();
            let Some(r) = slot.as_ref() else { return };
            if r.written.elapsed() < self.cfg.timings.renew {
                return;
            }
            let at = r.clock.map(|(t, at)| t + CDuration::from_std(at.elapsed()).unwrap_or_default()).unwrap_or_else(now);
            (r.store.clone(), r.crew.clone(), ClaimFile { renewed_at: fmt_time(at), ..r.file.clone() })
        };
        if store.write_own(&baton_path(&file.device), &serde_json::to_vec_pretty(&file).unwrap()).await.is_err() {
            return; // tried again at the next tick
        }
        if let Some(r) = self.renewal.lock().unwrap().as_mut() {
            if r.crew == crew && r.file.world == file.world && r.file.since == file.since {
                r.written = Instant::now();
            }
        }
        // Keep the own copy of the claim current when the engine is free; otherwise the next
        // catch up reads the file again.
        if let Ok(mut g) = self.inner.try_lock() {
            if let Some(c) = g.crews.get_mut(&crew) {
                let written_at = c.cache.now();
                c.cache.claims.insert(file.device.clone(), SeenClaim { claim: file.clone(), written_at });
                c.cache.stamps.remove(&baton_path(&file.device));
            }
        }
    }

    async fn update_claim(&self, g: &mut Inner) {
        let before = g.claim.as_ref().map(|c| (c.crew.clone(), c.world.clone(), c.since.clone()));
        self.update_claim_inner(g).await;
        self.sync_renewal(g);
        let after = g.claim.as_ref().map(|c| (c.crew.clone(), c.world.clone(), c.since.clone()));
        if before != after {
            self.poke.notify_one();
            let _ = g.local.save_claims(&g.claim.as_ref().map(|c| (&c.crew, &c.world, &c.since, &c.taken_over_from)));
        }
    }

    async fn update_claim_inner(&self, g: &mut Inner) {
        let desired = self.desired_claim(g);
        let device = g.device.clone();
        if let (Some(c), Some((crew, world))) = (g.claim.clone(), desired.clone()) {
            if c.crew == crew && c.world == world {
                let due = self.renewal.lock().unwrap().as_ref().is_none_or(|r| r.written.elapsed() >= self.cfg.timings.renew);
                if due {
                    let store_now = fmt_time(g.crews[&crew].cache.now());
                    let file = ClaimFile { device, world: Some(world), since: c.since.clone(), renewed_at: store_now, taken_over_from: c.taken_over_from.clone() };
                    if self.write_claim(g, &crew, &file).await.is_ok() {
                        if let Some(r) = self.renewal.lock().unwrap().as_mut() {
                            r.written = Instant::now();
                        }
                    }
                }
                return;
            }
        }
        if let Some(c) = g.claim.take() {
            // The renewal task must not write the old claim after the release.
            *self.renewal.lock().unwrap() = None;
            let t = fmt_time(g.crews.get(&c.crew).map(|x| x.cache.now()).unwrap_or_else(now));
            let file = ClaimFile { device: device.clone(), world: None, since: t.clone(), renewed_at: t, taken_over_from: None };
            let _ = self.write_claim(g, &c.crew, &file).await;
        }
        if let Some((crew, world)) = desired {
            let t = fmt_time(g.crews[&crew].cache.now());
            let file = ClaimFile { device, world: Some(world.clone()), since: t.clone(), renewed_at: t.clone(), taken_over_from: None };
            if self.write_claim(g, &crew, &file).await.is_ok() {
                g.claim = Some(MyClaim { crew, world, since: t, taken_over_from: None, taken_over_at: None });
            }
        }
    }

    // ------------------------------------------------------------ catch up (spec §6.1, §6.3)

    /// Lists every crew, reads what is new, places newer versions, prunes.
    pub async fn catch_up(&self) {
        let ids: Vec<String> = {
            let mut g = self.inner.lock().await;
            self.refresh_game(&mut g);
            g.crews.keys().cloned().collect()
        };
        for id in ids {
            let worlds = {
                let mut g = self.inner.lock().await;
                self.catch_up_crew(&mut g, &id).await
            };
            let Some(worlds) = worlds else { continue };
            // Downloads run without the engine lock.
            for w in worlds {
                self.place_world_unlocked(&id, &w).await;
            }
            let mut g = self.inner.lock().await;
            self.prune(&mut g, &id).await;
        }
        self.upgrade_storage().await;
        self.upload_changed().await;
        let mut g = self.inner.lock().await;
        self.update_claim(&mut g).await;
        self.log_check_summary(&g);
        self.publish(&mut g);
    }

    /// One line per crew check in the app log, written only when it differs from the last one.
    fn log_check_summary(&self, g: &Inner) {
        let ok = g.crews.values().filter(|c| c.status == CrewStatus::Ok).count();
        let shared = g.worlds.iter().filter(|w| w.crew.is_some()).count();
        let waiting = g.pending.values().filter(|p| matches!(p, Pending::Waiting { .. })).count();
        let cant = g.pending.values().filter(|p| matches!(p, Pending::CantPlace { .. })).count();
        let line = format!(
            "crew check: {ok} of {} crews reachable; {shared} shared worlds; {waiting} waiting for the game, {cant} can't be placed",
            g.crews.len()
        );
        let mut last = self.check_summary.lock().unwrap();
        if *last != line {
            applog::info(&line);
            *last = line;
        }
    }

    /// Reads what is new in the crew's storage. Returns the worlds to place afterwards (`None`:
    /// the crew could not be reached).
    async fn catch_up_crew(&self, g: &mut Inner, crew: &str) -> Option<Vec<String>> {
        if !self.connect(g, crew).await {
            return None;
        }
        let store = g.crews[crew].store.clone()?;
        let entries = match store.list("").await {
            Ok(e) => e,
            Err(e) => {
                self.store_failed(g, crew, e);
                return None;
            }
        };
        let store_now = match store.now().await {
            Ok(t) => parse_time(&t).unwrap_or_else(now),
            Err(e) => {
                self.store_failed(g, crew, e);
                return None;
            }
        };
        {
            let c = g.crews.get_mut(crew).unwrap();
            c.status = CrewStatus::Ok;
            c.cache.store_now = Some((store_now, Instant::now()));
        }
        let mut listed: HashSet<String> = HashSet::new();
        let mut blobs: BTreeMap<String, BTreeMap<String, DateTime<Utc>>> = BTreeMap::new();
        for e in &entries {
            listed.insert(e.path.clone());
            let cache = &g.crews[crew].cache;
            let need = match classify(&e.path) {
                PathKind::Crew => cache.crew_file.is_none(),
                PathKind::Member(_) | PathKind::Baton(_) => cache.stamps.get(&e.path) != Some(&stamp(e)),
                PathKind::World(w) => !cache.worlds.contains_key(w),
                PathKind::Name(_) => !cache.name_paths.contains(&e.path),
                PathKind::Version(w) => cache.versions.get(w).is_none_or(|v| !v.contains_key(&e.path)),
                PathKind::Choice(_) => !cache.choice_paths.contains(&e.path),
                PathKind::Blob(w, sha) => {
                    blobs.entry(w.to_string()).or_default().insert(sha.to_string(), parse_time(&e.written_at).unwrap_or(store_now));
                    false
                }
                PathKind::Other => false,
            };
            if !need {
                continue;
            }
            let Ok(bytes) = store.read(&e.path).await else { continue };
            let written_at = parse_time(&e.written_at).unwrap_or(store_now);
            let c = &mut g.crews.get_mut(crew).unwrap().cache;
            match classify(&e.path) {
                PathKind::Crew => c.crew_file = serde_json::from_slice(&bytes).ok(),
                PathKind::Member(d) => {
                    if let Ok(m) = serde_json::from_slice::<MemberFile>(&bytes) {
                        c.members.insert(d.to_string(), (written_at, m));
                        c.stamps.insert(e.path.clone(), stamp(e));
                    }
                }
                PathKind::Baton(d) => {
                    if let Ok(claim) = serde_json::from_slice::<ClaimFile>(&bytes) {
                        c.claims.insert(d.to_string(), SeenClaim { claim, written_at });
                        c.stamps.insert(e.path.clone(), stamp(e));
                    }
                }
                PathKind::World(w) => {
                    if let Ok(f) = serde_json::from_slice::<WorldFile>(&bytes) {
                        c.worlds.insert(w.to_string(), f);
                    }
                }
                PathKind::Name(w) => {
                    c.name_paths.insert(e.path.clone());
                    if let Ok(n) = serde_json::from_slice::<NameFile>(&bytes) {
                        let newer = c.names.get(w).is_none_or(|old| (parse_time(&n.at), &n.device) > (parse_time(&old.at), &old.device));
                        if newer {
                            c.names.insert(w.to_string(), n);
                        }
                    }
                }
                PathKind::Version(w) => {
                    if let Ok(v) = serde_json::from_slice::<VersionFile>(&bytes) {
                        c.versions.entry(w.to_string()).or_default().insert(e.path.clone(), v);
                    }
                }
                PathKind::Choice(w) => {
                    c.choice_paths.insert(e.path.clone());
                    if let Ok(ch) = serde_json::from_slice::<ChoiceFile>(&bytes) {
                        c.choices.entry(w.to_string()).or_default().push(ch);
                    }
                }
                _ => {}
            }
        }
        let device = g.device.clone();
        {
            let c = &mut g.crews.get_mut(crew).unwrap().cache;
            for vs in c.versions.values_mut() {
                vs.retain(|p, _| listed.contains(p));
            }
            c.members.retain(|d, _| listed.contains(&member_path(d)));
            c.claims.retain(|d, _| listed.contains(&baton_path(d)));
            c.blobs = blobs;
        }
        // Managers and the invite link change rarely: ask at the slow pace only.
        if g.crews[crew].cache.aux_at.is_none_or(|t| t.elapsed() >= self.cfg.timings.poll) {
            if let Ok(m) = store.managers().await {
                g.crews.get_mut(crew).unwrap().cache.managers = m;
            }
            let is_manager = g.crews[crew].cache.managers.contains(&device);
            let link = if is_manager { store.invite_link().await.ok().flatten() } else { None };
            let c = &mut g.crews.get_mut(crew).unwrap().cache;
            c.invite_link = link;
            c.aux_at = Some(Instant::now());
        }
        // How full the storage is: managers only, every few minutes.
        let is_manager = g.crews[crew].cache.managers.contains(&device);
        if !is_manager {
            let c = &mut g.crews.get_mut(crew).unwrap().cache;
            (c.usage, c.usage_at) = (None, None);
        } else if g.crews[crew].cache.usage_at.is_none_or(|t| t.elapsed() >= self.cfg.timings.storage_every) {
            let usage = store.usage().await;
            let c = &mut g.crews.get_mut(crew).unwrap().cache;
            match usage {
                Ok(u) => c.usage = u,
                Err(e) => applog::warn(&format!("could not read the storage use of crew {crew}: {e}")),
            }
            c.usage_at = Some(Instant::now());
        }
        self.write_member(g, crew, false).await;
        // Names from the crew.
        let mut renamed = false;
        let crew_names: Vec<(String, String, bool)> = {
            let c = &g.crews[crew].cache;
            c.worlds
                .iter()
                .map(|(w, f)| {
                    let named = c.names.get(w);
                    (w.clone(), named.map(|n| n.name.clone()).unwrap_or_else(|| f.name.clone()), named.is_some() || f.created_by != device)
                })
                .collect()
        };
        for (w, name, apply) in crew_names {
            if let Some(lw) = g.worlds.iter_mut().find(|x| x.world == w && x.crew.as_deref() == Some(crew)) {
                if apply && lw.name.as_deref() != Some(&name) {
                    lw.name = Some(name);
                    lw.name_is_suggested = false;
                    renamed = true;
                }
            }
        }
        if renamed {
            g.save_worlds();
        }
        Some(g.crews[crew].cache.worlds.keys().cloned().collect())
    }

    /// The creator's app brings each crew's storage up to this app's version (a Cloudflare crew's
    /// Worker), once per start; a failure leaves the old one running and is tried again later.
    /// Other members' apps have nothing to do.
    async fn upgrade_storage(&self) {
        let due: Vec<(String, CrewAddress, String)> = {
            let mut g = self.inner.lock().await;
            let retry = self.cfg.timings.upgrade_retry;
            let mut out = Vec::new();
            for (id, c) in g.crews.iter_mut() {
                if !c.record.address.created_by_me || c.status != CrewStatus::Ok || c.upgrade_at.is_none_or(|t| t > Instant::now()) {
                    continue;
                }
                match self.cfg.secrets.get(&format!("{id}:cloudflare-token")) {
                    Some(token) => {
                        c.upgrade_at = Some(Instant::now() + retry);
                        out.push((id.clone(), c.record.address.clone(), token));
                    }
                    None => c.upgrade_at = None,
                }
            }
            out
        };
        for (id, address, token) in due {
            let Some(conn) = self.connector(address.kind) else { continue };
            match conn.upgrade(&address, &token).await {
                Ok(upgraded) => {
                    let mut g = self.inner.lock().await;
                    if let Some(c) = g.crews.get_mut(&id) {
                        c.upgrade_at = None;
                        c.upgrade_error = None;
                        if upgraded {
                            c.cache.usage_at = None;
                        }
                    }
                    // The updated storage may take saves that were too large: check them now.
                    if upgraded {
                        let worlds: HashSet<String> = g.worlds.iter().filter(|w| w.crew.as_deref() == Some(id.as_str())).map(|w| w.world.clone()).collect();
                        for (_, f) in g.send_failed.iter_mut().filter(|(w, f)| worlds.contains(*w) && f.error == StoreError::TooLarge) {
                            f.next = Instant::now();
                        }
                    }
                }
                // Not reached: no reason to warn the creator; tried again soon.
                Err(ActionError::Store(StoreError::Network)) => {
                    if let Some(c) = self.inner.lock().await.crews.get_mut(&id) {
                        c.upgrade_at = Some(Instant::now() + self.cfg.timings.send_retry);
                    }
                }
                Err(e) => {
                    applog::error(&format!("could not upgrade the storage of crew {id}: {e}"));
                    if let Some(c) = self.inner.lock().await.crews.get_mut(&id) {
                        c.upgrade_error = Some(e);
                    }
                }
            }
        }
    }

    async fn write_member(&self, g: &mut Inner, crew: &str, force: bool) {
        let Some(store) = Self::store_of(g, crew) else { return };
        let facts = g.facts();
        let key = serde_json::to_string(&(&facts, &g.game.mod_facts, g.me())).unwrap_or_default();
        let due = match &g.crews[crew].member_written {
            None => true,
            Some((t, k)) => force || *k != key || t.elapsed() >= self.cfg.timings.member_every,
        };
        if !due {
            return;
        }
        let c = &g.crews[crew];
        let m = MemberFile {
            device: g.device.clone(),
            name: g.me(),
            app_version: self.cfg.app_version.clone(),
            platform: self.cfg.platform.clone(),
            last_seen: fmt_time(c.cache.now()),
            game: facts,
            mods: g.game.mod_facts.clone(),
            lobby: None,
        };
        if store.write_own(&member_path(&g.device), &serde_json::to_vec_pretty(&m).unwrap()).await.is_ok() {
            let c = g.crews.get_mut(crew).unwrap();
            let t = c.cache.now();
            c.cache.members.insert(m.device.clone(), (t, m));
            c.member_written = Some((Instant::now(), key));
        }
    }

    /// Places the world's main head on this PC when it is newer and safe (spec §6.3, §4.3),
    /// holding the lock throughout (for actions; the rounds use `place_world_unlocked`).
    async fn place_world(&self, g: &mut Inner, crew: &str, world: &str) {
        let Some(job) = self.place_prepare(g, crew, world) else { return };
        let bytes = job.store.read(&blob_path(world, &job.head.sha256)).await;
        self.place_finish(g, job, bytes);
    }

    /// Like `place_world`, but the download runs without the engine lock.
    async fn place_world_unlocked(&self, crew: &str, world: &str) {
        let (job, bytes) = {
            let mut g = self.inner.lock().await;
            let Some(job) = self.place_prepare(&mut g, crew, world) else { return };
            drop(g);
            let bytes = job.store.read(&blob_path(world, &job.head.sha256)).await;
            (job, bytes)
        };
        let mut g = self.inner.lock().await;
        self.place_finish(&mut g, job, bytes);
        self.publish(&mut g);
    }

    /// Decides whether and where the main head goes; marks the world as receiving. `None`: nothing
    /// to download now.
    fn place_prepare(&self, g: &mut Inner, crew: &str, world: &str) -> Option<PlaceJob> {
        let (main, head, newest) = g.main_head(crew, world)?;
        if newest.fork {
            g.pending.remove(world);
            return None;
        }
        if g.transfers.contains_key(world) {
            return None; // another round is moving this world already
        }
        let wf = g.crews[crew].cache.worlds.get(world).cloned()?;
        let mut arrived = false;
        let idx = match g.world_idx(world) {
            Some(i) => {
                if g.worlds[i].crew.as_deref() != Some(crew) {
                    return None;
                }
                i
            }
            None => {
                let attached = g.attached();
                let same = g.slots.iter().find(|(f, i)| i.sha256 == head.sha256 && !attached.contains(*f)).map(|(f, _)| f.clone());
                g.worlds.push(LocalWorld {
                    world: world.to_string(),
                    crew: Some(crew.to_string()),
                    site: wf.site.clone(),
                    slot: same.clone(),
                    slot_created_by_app: false,
                    name: Some(g.crews[crew].cache.names.get(world).map(|n| n.name.clone()).unwrap_or_else(|| wf.name.clone())),
                    name_is_suggested: false,
                    started_at: wf.created_at.clone(),
                    last_sha256: if same.is_some() { head.sha256.clone() } else { String::new() },
                    last_version: same.as_ref().map(|_| main.clone()),
                    copy_of: None,
                    superseded_slots: vec![],
                    gone_slots: vec![],
                    removed: false,
                    was_shared: false,
                    unshared_from: None,
                });
                g.save_worlds();
                arrived = same.is_none();
                g.worlds.len() - 1
            }
        };
        let w = g.worlds[idx].clone();
        let slot_info = w.slot.as_ref().and_then(|s| g.slots.get(s)).cloned();
        if slot_info.as_ref().map(|i| &i.sha256) == Some(&head.sha256) {
            g.pending.remove(world);
            if w.last_version.as_deref() != Some(&main) || w.last_sha256 != head.sha256 {
                let lw = &mut g.worlds[idx];
                lw.last_version = Some(main);
                lw.last_sha256 = head.sha256.clone();
                g.save_worlds();
            }
            return None;
        }
        if let Some(i) = &slot_info {
            if i.sha256 != w.last_sha256 {
                return None; // played here and not uploaded yet: upload first
            }
        }
        if slot_info.is_none() && w.last_version.as_deref() == Some(&main) {
            return None; // removed in the game; place again only when something newer arrives
        }
        if let Err(needs_update) = self.check_placeable(g, &head, &w.site) {
            if !matches!(g.pending.get(world), Some(Pending::CantPlace { .. })) {
                let why = if needs_update { "this PC's game is older" } else { "the save can't be read here" };
                applog::warn(&format!("world {world}: the crew's newest version can't be placed: {why}"));
            }
            g.pending.insert(world.to_string(), Pending::CantPlace { from: head.player.clone(), needs_update });
            return None;
        }
        let keep_old = slot_info.is_some()
            && (!w.slot_created_by_app || w.last_version.as_ref().is_some_and(|lv| *lv != main && newest.heads.contains(lv)));
        let target = match (&w.slot, keep_old) {
            (Some(s), false) if w.slot_created_by_app => s.clone(),
            _ => lowest_free_slot(&g.existing_files(), &w.site),
        };
        let overwrite = slot_info.is_some() && !keep_old;
        if !g.safe_to_write(&target) {
            g.pending.insert(world.to_string(), Pending::Waiting { from: head.player.clone() });
            return None;
        }
        let store = Self::store_of(g, crew)?;
        g.game.paths.as_ref()?;
        g.transfers.insert(world.to_string(), WorldState::Receiving { from: head.player.clone(), fraction: 0.0 });
        self.publish(g);
        Some(PlaceJob {
            crew: crew.to_string(),
            world: world.to_string(),
            store,
            head,
            main,
            target,
            overwrite,
            arrived,
            slot_sha: slot_info.map(|i| i.sha256),
            planned: w,
            loads: g.loads,
        })
    }

    /// Writes the downloaded save into the saves folder, if nothing relevant changed meanwhile.
    fn place_finish(&self, g: &mut Inner, job: PlaceJob, bytes: Result<Vec<u8>, StoreError>) {
        let PlaceJob { crew, world, head, main, target, overwrite, arrived, planned, slot_sha, loads, .. } = job;
        g.transfers.remove(&world);
        let bytes = match bytes {
            Ok(b) => b,
            // The version's save is missing: a problem of this version, not of the crew.
            Err(e) if world_problem(&e) => {
                applog::warn(&format!("world {world}: the crew's newest save is missing ({e})"));
                g.pending.insert(world.clone(), Pending::CantPlace { from: head.player.clone(), needs_update: false });
                return;
            }
            Err(e) => {
                applog::warn(&format!("could not download world {world}: {e}"));
                return self.store_failed(g, &crew, e);
            }
        };
        // The game went on while the save travelled (the player may have loaded this very
        // world): read its state again before deciding to write.
        self.refresh_game(g);
        if sha256_hex(&bytes) != head.sha256 || parse_header(&bytes).is_none() {
            applog::warn(&format!("world {world}: the downloaded save doesn't match its version"));
            g.pending.insert(world.clone(), Pending::CantPlace { from: head.player.clone(), needs_update: false });
            return;
        }
        // Something may have changed while the save travelled (the lock was free): plan again next round.
        let Some(idx) = g.world_idx(&world) else { return };
        let now_slot_sha = planned.slot.as_ref().and_then(|s| g.slots.get(s)).map(|i| i.sha256.clone());
        let lw = &g.worlds[idx];
        if lw.crew != planned.crew
            || lw.slot != planned.slot
            || lw.last_sha256 != planned.last_sha256
            || lw.last_version != planned.last_version
            || now_slot_sha != slot_sha
            || g.main_head(&crew, &world).is_none_or(|(m, _, _)| m != main)
        {
            return;
        }
        let Some(paths) = g.game.paths.clone() else { return };
        if g.loads != loads || !g.safe_to_write(&target) {
            g.pending.insert(world.clone(), Pending::Waiting { from: head.player.clone() });
            return;
        }
        if let Err(e) = place_file(&paths.saves(), &target, &bytes, overwrite) {
            applog::error(&format!("could not place {target}: {e}"));
            return;
        }
        let meta = std::fs::metadata(paths.saves().join(&target)).ok();
        g.slots.insert(
            target.clone(),
            SlotInfo {
                size: bytes.len() as u64,
                mtime: meta.as_ref().map(crate::util::mtime).unwrap_or_else(now),
                sha256: head.sha256.clone(),
                header: parse_header(&bytes),
                changed_at: Instant::now(),
            },
        );
        g.take_slot(&target, &world);
        let lw = &mut g.worlds[idx];
        if lw.slot.as_deref() != Some(&target) {
            if let Some(old) = lw.slot.take() {
                if slot_sha.is_some() {
                    lw.superseded_slots.push(old);
                } else {
                    lw.gone_slots.push(old);
                }
            }
            lw.slot = Some(target.clone());
            lw.slot_created_by_app = true;
        }
        lw.last_sha256 = head.sha256.clone();
        lw.last_version = Some(main);
        g.pending.remove(&world);
        g.save_worlds();
        applog::info(&format!("placed world {world} from crew {crew} as {target} (tick {})", head.tick));
        if arrived && head.device != g.device {
            g.push_notice(NoticeKind::WorldArrived { world, from: head.player.clone() }, &*self.sink);
        }
    }

    /// `Err(true)`: this PC's game is older; `Err(false)`: another check failed (spec §6.3).
    ///
    /// The game builds decide first: a PC whose build equals or exceeds the one that wrote the head
    /// can read it whatever the save format says (the game writes the new format only after it has
    /// saved with the new build). The format rule applies only when the builds cannot be compared.
    fn check_placeable(&self, g: &Inner, head: &VersionFile, site: &str) -> Result<(), bool> {
        let mine = g.facts();
        let by_build = match (mine.steam_build, head.game.steam_build) {
            (Some(a), Some(b)) => Some(a.cmp(&b)),
            _ => match (mine.version.as_deref(), head.game.version.as_deref()) {
                (Some(a), Some(b)) => Some(sync::cmp_version(a, b)),
                // Data stamps tell only "the same".
                _ => match (mine.data_stamp.as_deref(), head.game.data_stamp.as_deref()) {
                    (Some(a), Some(b)) if a == b => Some(std::cmp::Ordering::Equal),
                    _ => None,
                },
            },
        };
        match by_build {
            Some(o) if o.is_lt() => return Err(true),
            Some(_) => {}
            None => {
                let formats = g.slots.values().filter_map(|i| i.header.as_ref().map(|h| h.format)).chain(g.backups.values().map(|b| b.format));
                if formats.max().is_some_and(|max| head.format > max) {
                    return Err(true);
                }
            }
        }
        // The game's own sites ship with every install, so a PC that has never played a site can
        // still receive its worlds. Editor and Workshop sites may be missing on the receiving PC;
        // checking for them is an open point (amendments), so v0.1 places every world.
        let _ = site;
        Ok(())
    }

    /// Spec §6.5: best effort.
    async fn prune(&self, g: &mut Inner, crew: &str) {
        let Some(store) = Self::store_of(g, crew) else { return };
        let plan: Vec<(String, Vec<String>, Vec<String>)> = {
            let c = &g.crews[crew].cache;
            // A blob is written before the version file that names it: one this young may belong
            // to an upload still under way (or listed between its two writes), so it stays.
            let grace = CDuration::from_std(self.cfg.timings.lapse).unwrap_or_default();
            let settled = c.now() - grace;
            c.versions
                .iter()
                .map(|(w, vs)| {
                    let old: BTreeSet<String> =
                        c.blobs.get(w).map(|bs| bs.iter().filter(|(_, at)| **at <= settled).map(|(b, _)| b.clone()).collect()).unwrap_or_default();
                    let (v, b) = sync::prune(vs, c.choices.get(w).map(|x| x.as_slice()).unwrap_or(&[]), &old, 5);
                    (w.clone(), v, b)
                })
                .filter(|(_, v, b)| !v.is_empty() || !b.is_empty())
                .collect()
        };
        for (w, versions, blobs) in plan {
            for p in &versions {
                if store.delete(p).await.is_ok() {
                    if let Some(vs) = g.crews.get_mut(crew).unwrap().cache.versions.get_mut(&w) {
                        vs.remove(p);
                    }
                }
            }
            for b in &blobs {
                if store.delete(&blob_path(&w, b)).await.is_ok() {
                    if let Some(bs) = g.crews.get_mut(crew).unwrap().cache.blobs.get_mut(&w) {
                        bs.remove(b);
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------ the window's state

    fn publish(&self, g: &mut Inner) {
        let state = self.build_state(g);
        let json = serde_json::to_string(&state).unwrap_or_default();
        *self.snapshot.lock().unwrap() = state.clone();
        if json != g.last_published {
            g.last_published = json;
            self.sink.state(&state);
        }
    }

    fn build_state(&self, g: &Inner) -> AppState {
        let lang = g.language(self.system_language);
        let game_lang = g.game.language.unwrap_or(Language::En);
        let t = now();
        let mut worlds: Vec<(Option<DateTime<Utc>>, WorldView)> = g.worlds.iter().filter(|w| !w.removed).map(|w| self.world_view(g, w, lang, game_lang, t)).collect();
        worlds.sort_by_key(|w| std::cmp::Reverse(w.0));
        let open_world = g.open_slot().and_then(|s| g.worlds.iter().find(|w| w.slot.as_ref() == Some(s))).map(|w| w.world.clone());
        AppState {
            device: g.device.clone(),
            me: g.me(),
            language: lang,
            game: GameInfo {
                found: g.game.paths.is_some(),
                running: g.game.running,
                account_id: g.game.paths.as_ref().map(|p| p.account_id.clone()),
                saves_folder: g.game.paths.as_ref().map(|p| p.saves().to_string_lossy().to_string()),
                version: g.game.session.version.clone(),
                steam_build: g.game.manifest.build,
                update_waiting: g.game.manifest.update_waiting(),
                language: g.game.language,
                mods: g.game.mods.clone(),
                open_world,
                hosting: g.game.running && g.game.session.hosting,
            },
            worlds: worlds.into_iter().map(|(_, w)| w).collect(),
            crews: g.crews.values().map(|c| self.crew_view(g, c)).collect(),
            settings: g.settings.clone(),
            notices: g.notices.clone(),
        }
    }

    /// What the window shows for a save that could not be sent.
    fn failure_state(&self, g: &Inner, w: &LocalWorld, f: &SendFailure) -> WorldState {
        let retry_at = fmt_time(f.retry_at);
        match &f.error {
            StoreError::TooLarge => {
                // Unknown limit (the storage didn't say): just below this save.
                let l = f.limit.unwrap_or(FileLimit { max: f.size.saturating_sub(1), needs_update: false });
                let crew = w.crew.as_ref().and_then(|c| g.crews.get(c));
                let updater = crew.filter(|c| !c.record.address.created_by_me).map(|c| {
                    let by = c.cache.crew_file.as_ref().map(|f| f.created_by.clone()).unwrap_or_default();
                    g.member_name(c, &by)
                });
                WorldState::TooLarge { limit_mib: (l.max.min(u32::MAX as u64 * MIB) / MIB) as u32, needs_storage_update: l.needs_update, updater }
            }
            StoreError::StorageFull => WorldState::StorageFull { retry_at },
            e => WorldState::SendFailed {
                problem: match e {
                    StoreError::Network => SendProblem::Network,
                    StoreError::Rejected | StoreError::Unauthorized | StoreError::NotFound | StoreError::AlreadyExists => SendProblem::Rejected,
                    StoreError::Quota => SendProblem::Quota,
                    _ => SendProblem::Other,
                },
                retry_at,
            },
        }
    }

    fn world_view(&self, g: &Inner, w: &LocalWorld, lang: Language, game_lang: Language, t: DateTime<Utc>) -> (Option<DateTime<Utc>>, WorldView) {
        let (name, name_is_suggested) = g.display_name(w, lang);
        let slot = w.slot.as_ref().and_then(|s| g.slots.get(s));
        let crew = w.crew.as_ref().and_then(|c| g.crews.get(c));
        let head = w.crew.as_ref().and_then(|c| g.main_head(c, &w.world));
        let me = g.me();
        let lapse = CDuration::from_std(self.cfg.timings.lapse).unwrap();
        let stale = CDuration::from_std(self.cfg.timings.stale).unwrap();
        let deleted = g.is_deleted(w);
        let playing_here = g.open_slot().is_some() && g.open_slot() == w.slot.as_ref();
        let holder = crew.and_then(|c| sync::holder(&c.cache.claims(), &w.world, c.cache.now(), stale, lapse));
        let fork = head.as_ref().filter(|(_, _, n)| n.fork).map(|(_, _, n)| {
            let vs = &crew.unwrap().cache.versions[&w.world];
            ForkView {
                heads: n
                    .heads
                    .iter()
                    .filter_map(|h| vs.get(h).map(|v| ForkHead { id: h.clone(), by: v.player.clone(), at: v.uploaded_at.clone(), play_ticks: v.tick }))
                    .collect(),
            }
        });
        let failed = g.send_failed.get(&w.world).filter(|f| w.crew.is_some() && slot.is_some_and(|s| s.sha256 == f.sha));
        let state = if let Some(s) = g.transfers.get(&w.world) {
            s.clone()
        } else if let Some(f) = failed {
            self.failure_state(g, w, f)
        } else if fork.is_some() {
            WorldState::TwoVersions
        } else if let Some(h) = holder.as_ref().filter(|h| h.device != g.device) {
            let name = g.member_name(crew.unwrap(), &h.device);
            if h.stale {
                WorldState::StoppedResponding { device: h.device.clone(), name, silent_since: fmt_time(h.renewed), free_at: fmt_time(h.renewed + lapse) }
            } else {
                WorldState::Playing { device: h.device.clone(), name, since: h.since.clone() }
            }
        } else if let Some(Pending::Waiting { from }) = g.pending.get(&w.world) {
            WorldState::WaitingForGame { from: from.clone() }
        } else if playing_here {
            WorldState::YouArePlaying
        } else if let Some(Pending::CantPlace { from, needs_update }) = g.pending.get(&w.world) {
            WorldState::CantPlace { from: from.clone(), needs_update: *needs_update }
        } else if deleted {
            WorldState::DeletedInGame
        } else if w.crew.is_none() {
            WorldState::OnlyHere
        } else {
            WorldState::UpToDate
        };
        // A deleted world is described by the game's newest backup of its slot.
        let backup = if slot.is_none() && deleted { g.backups.values().filter(|b| w.slot.iter().chain(&w.gone_slots).chain(&w.superseded_slots).any(|s| *s == b.slot)).max_by_key(|b| b.mtime) } else { None };
        let last_played = match (&head, slot) {
            (Some((_, v, _)), s) if s.is_none_or(|s| s.sha256 == v.sha256) => {
                Some(Played { at: v.uploaded_at.clone(), by: v.player.clone(), with: v.with.clone().unwrap_or_default(), hosted: v.hosted })
            }
            (_, Some(s)) => Some(Played { at: fmt_time(s.mtime), by: me.clone(), with: vec![], hosted: false }),
            _ => backup.map(|b| Played { at: fmt_time(b.mtime), by: me.clone(), with: vec![], hosted: false }),
        };
        let sort_key = last_played.as_ref().and_then(|p| parse_time(&p.at));
        let play_ticks =
            slot.and_then(|s| s.header.as_ref().map(|h| h.tick as u64)).or(head.as_ref().map(|(_, v, _)| v.tick)).or(backup.map(|b| b.tick)).unwrap_or(0);
        let size = slot.map(|s| s.size).or(head.as_ref().map(|(_, v, _)| v.size)).or(backup.map(|b| b.size)).unwrap_or(0);
        let game_row = slot.map(|s| words::game_row(game_lang, s.mtime, t, s.size, play_ticks));
        let (game_version, mods) = match &head {
            Some((_, v, _)) => (v.game.version.clone(), v.mods.iter().map(|m| m.to_ref()).collect()),
            None => (g.game.session.version.clone(), g.game.mods.clone()),
        };
        let view = WorldView {
            world: w.world.clone(),
            name,
            name_is_suggested,
            site: w.site.clone(),
            site_title: site_title(&w.site),
            slot: w.slot.clone(),
            crew: w.crew.clone(),
            shared: w.crew.is_some(),
            state,
            last_played,
            play_ticks,
            size,
            game_row,
            game_version,
            mods,
            versions: self.versions_view(g, w),
            warnings: g.world_warnings(w),
            fork,
        };
        (sort_key, view)
    }

    fn versions_view(&self, g: &Inner, w: &LocalWorld) -> Vec<VersionView> {
        let mut out: Vec<VersionView> = Vec::new();
        let mut by_sha: HashMap<String, usize> = HashMap::new();
        let me = g.me();
        if let Some((file, s)) = w.slot.as_ref().and_then(|f| g.slots.get(f).map(|s| (f, s))) {
            by_sha.insert(s.sha256.clone(), out.len());
            out.push(VersionView {
                id: format!("slot:{file}"),
                at: fmt_time(s.mtime),
                by: Some(me.clone()),
                with: vec![],
                play_ticks: s.header.as_ref().map(|h| h.tick as u64).unwrap_or(0),
                on_this_pc: true,
                in_crew: false,
                current: true,
            });
        }
        if let Some(vs) = w.crew.as_ref().and_then(|c| g.crews.get(c)).and_then(|c| c.cache.versions.get(&w.world)) {
            for (p, v) in vs {
                if let Some(&i) = by_sha.get(&v.sha256) {
                    out[i].in_crew = true;
                    out[i].by = Some(v.player.clone());
                    continue;
                }
                by_sha.insert(v.sha256.clone(), out.len());
                out.push(VersionView {
                    id: format!("crew:{p}"),
                    at: v.uploaded_at.clone(),
                    by: Some(v.player.clone()),
                    with: v.with.clone().unwrap_or_default(),
                    play_ticks: v.tick,
                    on_this_pc: false,
                    in_crew: true,
                    current: false,
                });
            }
        }
        let stems: HashSet<&String> = w.slot.iter().chain(&w.superseded_slots).chain(&w.gone_slots).collect();
        for (file, b) in &g.backups {
            if !stems.contains(&b.slot) {
                continue;
            }
            if let Some(&i) = by_sha.get(&b.sha256) {
                if !out[i].on_this_pc {
                    out[i].on_this_pc = true;
                    out[i].id = format!("backup:{file}");
                }
                continue;
            }
            by_sha.insert(b.sha256.clone(), out.len());
            out.push(VersionView {
                id: format!("backup:{file}"),
                at: fmt_time(b.mtime),
                by: None,
                with: vec![],
                play_ticks: b.tick,
                on_this_pc: true,
                in_crew: false,
                current: false,
            });
        }
        out.sort_by(|a, b| b.current.cmp(&a.current).then_with(|| parse_time(&b.at).cmp(&parse_time(&a.at))));
        out
    }

    fn crew_view(&self, g: &Inner, c: &Crew) -> CrewView {
        let store_now = c.cache.now();
        let online = CDuration::from_std(self.cfg.timings.online).unwrap();
        let (stale, lapse) = (CDuration::from_std(self.cfg.timings.stale).unwrap(), CDuration::from_std(self.cfg.timings.lapse).unwrap());
        let claims = c.cache.claims();
        let mut members: Vec<MemberView> = c
            .cache
            .members
            .iter()
            .map(|(d, (written, m))| {
                let playing = claims
                    .iter()
                    .find(|x| x.claim.device == *d && x.claim.world.is_some() && store_now - x.written_at < lapse)
                    .and_then(|x| x.claim.world.clone())
                    .filter(|w| sync::holder(&claims, w, store_now, stale, lapse).is_some_and(|h| h.device == *d));
                MemberView {
                    device: d.clone(),
                    name: m.name.clone(),
                    is_me: *d == g.device,
                    manager: c.cache.managers.contains(d),
                    online: store_now - *written < online,
                    last_seen: Some(m.last_seen.clone()),
                    platform: m.platform.clone(),
                    game_version: m.game.version.clone(),
                    update_waiting: matches!((m.game.steam_build, m.game.steam_target_build), (Some(a), Some(b)) if a != b && b != 0),
                    mods: m.mods.iter().map(|f| f.to_ref()).collect(),
                    playing,
                }
            })
            .collect();
        members.sort_by(|a, b| b.is_me.cmp(&a.is_me).then_with(|| a.name.cmp(&b.name)));
        let counted: Vec<&MemberFile> =
            c.cache.members.values().filter(|(written, _)| store_now - *written < CDuration::days(14)).map(|(_, m)| m).collect();
        let me_manager = c.cache.managers.contains(&g.device);
        CrewView {
            crew: c.record.address.crew.clone(),
            name: c.cache.crew_file.as_ref().map(|f| f.name.clone()).unwrap_or_else(|| c.record.address.name.clone()),
            kind: c.record.address.kind,
            me_manager,
            members,
            differences: sync::differences(&counted, &g.device),
            invite_link: if me_manager { c.cache.invite_link.clone() } else { None },
            storage: if me_manager { c.cache.usage.as_ref().map(|u| Self::storage_use(c, u)) } else { None },
            storage_update_failed: c.upgrade_error.clone(),
        }
    }

    /// The storage's use with world names as the crew sees them (worlds without a name file
    /// yet are left out of the list, not out of the total).
    fn storage_use(c: &Crew, u: &StoreUsage) -> StorageUse {
        let name = |w: &str| c.cache.names.get(w).map(|n| n.name.clone()).or_else(|| c.cache.worlds.get(w).map(|f| f.name.clone()));
        StorageUse {
            used_bytes: u.used_bytes,
            limit_bytes: u.limit_bytes,
            biggest: u.worlds.iter().filter_map(|(w, bytes)| Some(WorldUse { name: name(w)?, bytes: *bytes })).collect(),
        }
    }

    // ------------------------------------------------------------ actions

    async fn share_locked(&self, g: &mut Inner, world: &str, crew: &str) -> Result<(), ActionError> {
        let idx = g.world_idx(world).ok_or_else(|| ActionError::Other("unknown world".into()))?;
        let store = Self::store_of(g, crew).ok_or(ActionError::Store(StoreError::Network))?;
        if g.worlds[idx].crew.as_deref() == Some(crew) {
            return Ok(());
        }
        let lang = g.language(self.system_language);
        let w = g.worlds[idx].clone();
        let slot = w.slot.clone().ok_or_else(|| ActionError::Other("this world has no save on this PC".into()))?;
        let header = g.slots.get(&slot).and_then(|s| s.header.clone()).ok_or_else(|| ActionError::Other("save not readable".into()))?;
        let (name, _) = g.display_name(&w, lang);
        let wf = WorldFile {
            world: w.world.clone(),
            site: w.site.clone(),
            recipe: header.recipe.clone(),
            ground_stamp: header.ground_stamp.clone(),
            name: name.chars().take(60).collect(),
            created_by: g.device.clone(),
            created_at: store.now().await.map_err(store_action_err)?,
        };
        match store.write_new(&world_path(world), &serde_json::to_vec_pretty(&wf).unwrap()).await {
            Ok(()) | Err(StoreError::AlreadyExists) => {}
            Err(e) => return Err(store_action_err(e)),
        }
        g.crews.get_mut(crew).unwrap().cache.worlds.insert(world.to_string(), wf);
        // Shared again with the crew it left: the world continues its last version there
        // (no "two versions"); an unchanged save is that version.
        let before = w.unshared_from.as_ref().filter(|(c, _)| c == crew).map(|(_, v)| v.clone());
        let before_sha = before.as_ref().and_then(|v| g.crews[crew].cache.versions.get(world)?.get(v)).map(|v| v.sha256.clone());
        let unchanged = before_sha.is_some() && g.slots.get(&slot).map(|i| &i.sha256) == before_sha.as_ref();
        {
            let lw = &mut g.worlds[idx];
            lw.crew = Some(crew.to_string());
            lw.was_shared = false;
            lw.last_version = before;
            lw.unshared_from = None;
            lw.last_sha256 = if unchanged { before_sha.unwrap_or_default() } else { String::new() };
        }
        g.save_worlds();
        if unchanged {
            self.publish(g);
            return Ok(());
        }
        let r = self.upload(g, idx).await;
        self.publish(g);
        r.map_err(store_action_err)
    }

    async fn stop_sharing_locked(&self, g: &mut Inner, world: &str, idx: usize) {
        let lw = &mut g.worlds[idx];
        lw.was_shared |= lw.crew.is_some();
        if let (Some(c), Some(v)) = (lw.crew.clone(), lw.last_version.clone()) {
            lw.unshared_from = Some((c, v));
        }
        lw.crew = None;
        lw.last_version = None;
        g.pending.remove(world);
        g.send_failed.remove(world);
        g.save_worlds();
        if g.claim.as_ref().is_some_and(|c| c.world == world) {
            g.claim.as_mut().unwrap().taken_over_at = None;
            self.update_claim(g).await;
        }
    }

    fn find_world(g: &Inner, world: &str) -> Result<usize, ActionError> {
        g.world_idx(world).ok_or_else(|| ActionError::Other("unknown world".into()))
    }

    fn crew_store(g: &Inner, crew: &str) -> Result<Arc<dyn CrewStore>, ActionError> {
        if !g.crews.contains_key(crew) {
            return Err(ActionError::Other("unknown crew".into()));
        }
        Self::store_of(g, crew).ok_or(ActionError::Store(StoreError::Network))
    }

    async fn add_crew(&self, g: &mut Inner, conn: Connected) -> Result<(), ActionError> {
        let id = conn.address.crew.clone();
        applog::info(&format!("crew {id}: added on this PC ({:?}, {})", conn.address.kind, if conn.address.created_by_me { "created here" } else { "joined" }));
        self.cfg.secrets.set(&secret_account(&id, conn.address.kind), &conn.secret).map_err(ActionError::Other)?;
        let record = CrewRecord { address: conn.address, joined_at: fmt_time(now()) };
        g.local.save_crew(&record).map_err(|e| ActionError::Other(e.to_string()))?;
        g.crews.insert(id.clone(), Crew { record, store: Some(conn.store), cache: CrewCache::default(), status: CrewStatus::Ok, member_written: None, upgrade_at: None, upgrade_error: None });
        if let Some(worlds) = self.catch_up_crew(g, &id).await {
            for w in worlds {
                self.place_world(g, &id, &w).await;
            }
            self.prune(g, &id).await;
        }
        self.publish(g);
        Ok(())
    }

    async fn create_crew(&self, kind: StoreKind, name: &str, credential: &str) -> Result<String, ActionError> {
        let conn = self.connector(kind).ok_or_else(|| ActionError::Other(format!("{kind:?} storage is not available")))?.clone();
        let (device, me) = {
            let g = self.inner.lock().await;
            (g.device.clone(), g.me())
        };
        let sink = self.sink.clone();
        let progress = move |step: &str, fraction: f32| {
            sink.progress(&Progress { op: "create_crew".into(), step: step.into(), fraction });
        };
        let connected = conn.create(name, credential, &device, &me, &progress).await?;
        let store = connected.store.clone();
        let crew = connected.address.crew.clone();
        let mut g = self.inner.lock().await;
        if kind == StoreKind::Cloudflare {
            let _ = self.cfg.secrets.set(&format!("{crew}:cloudflare-token"), credential);
        }
        self.add_crew(&mut g, connected).await?;
        let link = store.invite_link().await.map_err(store_action_err)?.ok_or_else(|| ActionError::Other("no invite link".into()))?;
        g.crews.get_mut(&crew).unwrap().cache.invite_link = Some(link.clone());
        self.publish(&mut g);
        Ok(link)
    }
}

#[async_trait]
impl Backend for Engine {
    async fn get_state(&self) -> AppState {
        self.snapshot.lock().unwrap().clone()
    }

    async fn set_window_visible(&self, visible: bool) {
        if self.visible.swap(visible, Ordering::SeqCst) != visible && visible {
            self.poke.notify_one();
        }
    }

    async fn rename_world(&self, world: &str, name: &str) -> Result<(), ActionError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 60 {
            return Err(ActionError::Other("name must be 1-60 characters".into()));
        }
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        if let Some(crew) = g.worlds[idx].crew.clone() {
            let store = Self::crew_store(&g, &crew)?;
            let at = store.now().await.map_err(store_action_err)?;
            let at_t = parse_time(&at).unwrap_or_else(now);
            let n = NameFile { name: name.to_string(), device: g.device.clone(), at: fmt_time(at_t) };
            let path = format!("worlds/{world}/name/{}-{}.json", fmt_basic(at_t), g.device);
            store.write_new(&path, &serde_json::to_vec_pretty(&n).unwrap()).await.map_err(store_action_err)?;
            let c = &mut g.crews.get_mut(&crew).unwrap().cache;
            c.name_paths.insert(path);
            c.names.insert(world.to_string(), n);
        }
        let lw = &mut g.worlds[idx];
        lw.name = Some(name.to_string());
        lw.name_is_suggested = false;
        g.save_worlds();
        self.publish(&mut g);
        Ok(())
    }

    async fn share_world(&self, world: &str, crew: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        Self::find_world(&g, world)?;
        Self::crew_store(&g, crew)?;
        self.share_locked(&mut g, world, crew).await
    }

    async fn stop_sharing(&self, world: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        self.stop_sharing_locked(&mut g, world, idx).await;
        self.publish(&mut g);
        Ok(())
    }

    async fn remove_world(&self, world: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        let w = g.worlds[idx].clone();
        if w.removed || !g.is_deleted(&w) {
            return Err(ActionError::NotAllowed);
        }
        if w.crew.is_some() || w.was_shared {
            self.stop_sharing_locked(&mut g, world, idx).await;
            // The record stays, hidden, so the crew's copy is not placed here again.
            g.worlds[idx].removed = true;
        } else {
            g.worlds.remove(idx);
        }
        g.transfers.remove(world);
        g.save_worlds();
        self.publish(&mut g);
        Ok(())
    }

    async fn restore_version(&self, world: &str, version: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        let w = g.worlds[idx].clone();
        let paths = g.game.paths.clone().ok_or_else(|| ActionError::Other("game not found".into()))?;
        let (bytes, at) = if let Some(p) = version.strip_prefix("crew:") {
            let crew = w.crew.clone().ok_or(ActionError::NotAllowed)?;
            let v = g.crews.get(&crew).and_then(|c| c.cache.versions.get(world)).and_then(|vs| vs.get(p)).cloned();
            let v = v.ok_or_else(|| ActionError::Other("version not found".into()))?;
            let store = Self::crew_store(&g, &crew)?;
            let b = store.read(&blob_path(world, &v.sha256)).await.map_err(store_action_err)?;
            if sha256_hex(&b) != v.sha256 {
                applog::warn(&format!("world {world}: the downloaded save doesn't match its version"));
                return Err(ActionError::Other("version damaged".into()));
            }
            (b, parse_time(&v.uploaded_at).unwrap_or_else(now))
        } else if let Some(f) = version.strip_prefix("backup:") {
            let b = g.backups.get(f).ok_or_else(|| ActionError::Other("version not found".into()))?;
            let at = b.mtime;
            (std::fs::read(paths.backups().join(f)).map_err(|e| ActionError::Other(e.to_string()))?, at)
        } else if let Some(f) = version.strip_prefix("slot:") {
            let s = g.slots.get(f).ok_or_else(|| ActionError::Other("version not found".into()))?;
            let at = s.mtime;
            (std::fs::read(paths.saves().join(f)).map_err(|e| ActionError::Other(e.to_string()))?, at)
        } else {
            return Err(ActionError::Other("unknown version".into()));
        };
        let header = parse_header(&bytes).ok_or_else(|| ActionError::Other("not a save".into()))?;
        let target = lowest_free_slot(&g.existing_files(), &w.site);
        if !g.safe_to_write(&target) {
            return Err(ActionError::GameRunning);
        }
        place_file(&paths.saves(), &target, &bytes, false).map_err(|e| ActionError::Other(e.to_string()))?;
        let lang = g.language(self.system_language);
        let (name, _) = g.display_name(&w, lang);
        let sha = sha256_hex(&bytes);
        let meta = std::fs::metadata(paths.saves().join(&target)).ok();
        g.slots.insert(
            target.clone(),
            SlotInfo {
                size: bytes.len() as u64,
                mtime: meta.as_ref().map(crate::util::mtime).unwrap_or_else(now),
                sha256: sha.clone(),
                header: Some(header),
                changed_at: Instant::now(),
            },
        );
        g.take_slot(&target, "");
        g.worlds.push(LocalWorld {
            world: new_id(),
            crew: None,
            site: w.site.clone(),
            slot: Some(target),
            slot_created_by_app: true,
            name: Some(format!("{name} ({})", words::day_month(lang, at))),
            name_is_suggested: false,
            started_at: fmt_time(now()),
            last_sha256: sha,
            last_version: None,
            copy_of: None,
            superseded_slots: vec![],
            gone_slots: vec![],
            removed: false,
            was_shared: false,
            unshared_from: None,
        });
        g.save_worlds();
        self.publish(&mut g);
        Ok(())
    }

    async fn take_over(&self, world: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        let crew = g.worlds[idx].crew.clone().ok_or(ActionError::NotAllowed)?;
        Self::crew_store(&g, &crew)?;
        let c = &g.crews[&crew];
        let (stale, lapse) = (CDuration::from_std(self.cfg.timings.stale).unwrap(), CDuration::from_std(self.cfg.timings.lapse).unwrap());
        let holder = sync::holder(&c.cache.claims(), world, c.cache.now(), stale, lapse).filter(|h| h.device != g.device).ok_or(ActionError::NotAllowed)?;
        if !holder.stale {
            return Err(ActionError::NotAllowed);
        }
        if let Some(old) = g.claim.take() {
            *self.renewal.lock().unwrap() = None;
            if old.crew != crew {
                let t = fmt_time(now());
                let file = ClaimFile { device: g.device.clone(), world: None, since: t.clone(), renewed_at: t, taken_over_from: None };
                let _ = self.write_claim(&mut g, &old.crew, &file).await;
            }
        }
        let t = fmt_time(g.crews[&crew].cache.now());
        let file = ClaimFile { device: g.device.clone(), world: Some(world.to_string()), since: t.clone(), renewed_at: t.clone(), taken_over_from: Some(holder.device.clone()) };
        self.write_claim(&mut g, &crew, &file).await.map_err(store_action_err)?;
        g.claim = Some(MyClaim {
            crew,
            world: world.to_string(),
            since: t,
            taken_over_from: Some(holder.device),
            taken_over_at: Some(Instant::now()),
        });
        self.sync_renewal(&g);
        self.publish(&mut g);
        Ok(())
    }

    async fn send_now(&self, world: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        Self::find_world(&g, world)?;
        if let Some(f) = g.send_failed.get_mut(world) {
            f.next = Instant::now();
            f.retry_at = now();
        }
        self.publish(&mut g);
        drop(g);
        // The watcher sends it at its next round; a crew that was unreachable is asked at once.
        self.poke.notify_one();
        Ok(())
    }

    async fn retry_storage_update(&self, crew: &str) -> Result<(), ActionError> {
        {
            let mut g = self.inner.lock().await;
            let c = g.crews.get_mut(crew).ok_or_else(|| ActionError::Other("unknown crew".into()))?;
            if c.upgrade_error.is_none() {
                return Ok(());
            }
            c.upgrade_at = Some(Instant::now());
        }
        self.upgrade_storage().await;
        let mut g = self.inner.lock().await;
        self.publish(&mut g);
        Ok(())
    }

    async fn choose_version(&self, world: &str, head: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let idx = Self::find_world(&g, world)?;
        let crew = g.worlds[idx].crew.clone().ok_or(ActionError::NotAllowed)?;
        let store = Self::crew_store(&g, &crew)?;
        let heads = g.crews[&crew].cache.versions.get(world).map(sync::heads).unwrap_or_default();
        if !heads.iter().any(|h| h == head) {
            return Err(ActionError::Other("not a current version".into()));
        }
        let at = parse_time(&store.now().await.map_err(store_action_err)?).unwrap_or_else(now);
        let choice = ChoiceFile { chosen: head.to_string(), others: heads.iter().filter(|h| *h != head).cloned().collect(), device: g.device.clone(), at: crate::util::fmt_time_ms(at) };
        let path = format!("worlds/{world}/choice/{}-{}.json", fmt_basic(at), g.device);
        store.write_new(&path, &serde_json::to_vec_pretty(&choice).unwrap()).await.map_err(store_action_err)?;
        let c = &mut g.crews.get_mut(&crew).unwrap().cache;
        c.choice_paths.insert(path);
        c.choices.entry(world.to_string()).or_default().push(choice);
        self.place_world(&mut g, &crew, world).await;
        self.publish(&mut g);
        Ok(())
    }

    async fn create_crew_cloudflare(&self, name: &str, api_token: &str) -> Result<String, ActionError> {
        self.create_crew(StoreKind::Cloudflare, name, api_token).await
    }

    async fn create_crew_folder(&self, name: &str, folder: &str) -> Result<String, ActionError> {
        self.create_crew(StoreKind::Folder, name, folder).await
    }

    async fn preview_join(&self, link: &str) -> Result<JoinPreview, ActionError> {
        let conn = self.connectors.iter().find(|c| c.handles(link)).ok_or(ActionError::BadLink)?;
        conn.preview(link).await
    }

    async fn join_crew(&self, link: &str) -> Result<(), ActionError> {
        let conn = self.connectors.iter().find(|c| c.handles(link)).ok_or(ActionError::BadLink)?.clone();
        let known = conn.link_crew(link);
        let (device, me, secret) = {
            let g = self.inner.lock().await;
            // Already in this crew (the link opened again): nothing to do, and the key stays.
            if known.as_ref().and_then(|id| g.crews.get(id)).is_some_and(|c| c.status == CrewStatus::Ok) {
                return Ok(());
            }
            let secret = known.as_ref().and_then(|id| self.cfg.secrets.get(&secret_account(id, conn.kind()))).filter(|s| !s.is_empty());
            (g.device.clone(), g.me(), secret)
        };
        let mut connected = match &secret {
            Some(s) => conn.rejoin(link, &device, &me, s).await?,
            None => conn.join(link, &device, &me).await?,
        };
        let mut g = self.inner.lock().await;
        // The creator stays the creator (its app keeps the crew's storage up to date).
        if let Some(c) = g.crews.get(&connected.address.crew) {
            connected.address.created_by_me |= c.record.address.created_by_me;
        }
        // Whatever the storage answered is what this PC uses from now on (a crew already listed
        // here is replaced, so a newly issued key is never dropped).
        self.add_crew(&mut g, connected).await
    }

    async fn leave_crew(&self, crew: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let c = g.crews.get(crew).ok_or_else(|| ActionError::Other("unknown crew".into()))?;
        let others = c.cache.members.keys().any(|d| *d != g.device);
        let mut removed = false;
        if let Some(store) = c.store.clone() {
            if g.claim.as_ref().is_some_and(|x| x.crew == crew) {
                g.claim = None;
                self.sync_renewal(&g);
            }
            match store.remove_member(&g.device).await {
                Ok(()) => removed = true,
                Err(StoreError::Rejected) if others => return Err(ActionError::NotAllowed),
                Err(_) => {}
            }
        }
        let kind = g.crews[crew].record.address.kind;
        // Not removed in the storage (unreachable): the secret stays, so joining again later
        // can show this device's key.
        if removed {
            self.cfg.secrets.delete(&secret_account(crew, kind));
        }
        g.local.delete_crew(crew);
        g.crews.remove(crew);
        applog::info(&format!("crew {crew}: left ({})", if removed { "removed from the storage" } else { "storage not reachable" }));
        let mut left = Vec::new();
        for w in g.worlds.iter_mut().filter(|w| w.crew.as_deref() == Some(crew)) {
            w.crew = None;
            w.last_version = None;
            left.push(w.world.clone());
        }
        for w in left {
            g.pending.remove(&w);
            g.transfers.remove(&w);
            g.send_failed.remove(&w);
        }
        g.save_worlds();
        self.publish(&mut g);
        Ok(())
    }

    async fn renew_invite(&self, crew: &str) -> Result<String, ActionError> {
        let mut g = self.inner.lock().await;
        let store = Self::crew_store(&g, crew)?;
        let link = store.renew_invite().await.map_err(store_action_err)?;
        g.crews.get_mut(crew).unwrap().cache.invite_link = Some(link.clone());
        self.publish(&mut g);
        Ok(link)
    }

    async fn make_manager(&self, crew: &str, device: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let store = Self::crew_store(&g, crew)?;
        store.make_manager(device).await.map_err(store_action_err)?;
        if let Ok(m) = store.managers().await {
            g.crews.get_mut(crew).unwrap().cache.managers = m;
        }
        self.publish(&mut g);
        Ok(())
    }

    async fn step_down(&self, crew: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        let store = Self::crew_store(&g, crew)?;
        store.step_down().await.map_err(store_action_err)?;
        if let Ok(m) = store.managers().await {
            let c = g.crews.get_mut(crew).unwrap();
            c.cache.managers = m;
            c.cache.invite_link = None;
        }
        self.publish(&mut g);
        Ok(())
    }

    async fn remove_member(&self, crew: &str, device: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        if device == g.device {
            return Err(ActionError::NotAllowed);
        }
        let store = Self::crew_store(&g, crew)?;
        store.remove_member(device).await.map_err(store_action_err)?;
        let c = g.crews.get_mut(crew).unwrap();
        c.cache.members.remove(device);
        c.cache.claims.remove(device);
        if let Ok(m) = store.managers().await {
            g.crews.get_mut(crew).unwrap().cache.managers = m;
        }
        // Removing renews the invite link where the storage does (the removed member's link
        // stops working): show the new one.
        if let Ok(link) = store.invite_link().await {
            g.crews.get_mut(crew).unwrap().cache.invite_link = link;
        }
        self.publish(&mut g);
        Ok(())
    }

    async fn dismiss_notice(&self, id: &str) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        g.notices.retain(|n| n.id != id);
        self.publish(&mut g);
        Ok(())
    }

    async fn set_settings(&self, settings: Settings) -> Result<(), ActionError> {
        let mut g = self.inner.lock().await;
        g.local.save_settings(&settings).map_err(|e| ActionError::Other(e.to_string()))?;
        g.settings = settings;
        self.publish(&mut g);
        Ok(())
    }
}

/// The connectors this crate provides (the folder store); the app adds Cloudflare's.
pub fn builtin_connectors() -> Vec<Arc<dyn Connector>> {
    vec![Arc::new(FolderConnector)]
}
