//! Automatic updates. The app asks the feed for a newer version at start and every 6 hours, downloads it in
//! the background and keeps it on disk. It installs it the next time the app starts (before the window opens)
//! or when the player asks for it, and never while a shared world is open in the game or a world is being
//! sent or received. The window shows a bar once a version is ready.
//!
//! The decisions (`check_due`, `installs_on_start`, `may_install_now`) are plain functions with unit tests.
//! Failures are quiet: a failed check is tried again at the next interval, a broken download is discarded.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dts_api::{AppState, Backend, WorldState};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::commands::BackendState;

/// The window listens for this event; the payload is an [`UpdateStatus`].
pub const EVENT_UPDATE: &str = "update";

/// How often the app asks for a newer version.
pub const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// Opening the window checks again when the last check is older than this.
const CHECK_ON_SHOW_AFTER: Duration = Duration::from_secs(3600);
/// The first check waits a little so the start itself stays fast.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(20);
/// How often the loop looks at what is due.
const TICK: Duration = Duration::from_secs(10);
/// The feed and the installer download must finish within this time.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(300);

// ---------------------------------------------------------------------------------------------- decisions

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateMode {
    /// Download in the background, install at the next start.
    #[default]
    Automatic,
    /// Download in the background, tell the player; install only when they restart.
    TellMe,
    /// No checks.
    Off,
}

/// Whether the loop should ask the feed now. `since_last` is the time since the last check, `None` if there was none yet.
pub fn check_due(mode: UpdateMode, since_last: Option<Duration>) -> bool {
    mode != UpdateMode::Off && since_last.is_none_or(|d| d >= CHECK_EVERY)
}

/// Whether showing the window should ask the feed now: the last check is more than an hour old.
pub fn check_due_on_show(mode: UpdateMode, since_last: Option<Duration>) -> bool {
    mode != UpdateMode::Off && since_last.is_none_or(|d| d > CHECK_ON_SHOW_AFTER)
}

/// Whether a downloaded version is installed by itself when the app starts.
pub fn installs_on_start(mode: UpdateMode) -> bool {
    mode == UpdateMode::Automatic
}

/// The game has a shared world open. A world the app does not know counts as shared, to be safe.
pub fn shared_world_open(s: &AppState) -> bool {
    match &s.game.open_world {
        None => false,
        Some(id) => s.worlds.iter().find(|w| &w.world == id).is_none_or(|w| w.shared),
    }
}

/// A world is being sent or received.
pub fn transfer_running(s: &AppState) -> bool {
    s.worlds.iter().any(|w| matches!(w.state, WorldState::Sending { .. } | WorldState::Receiving { .. }))
}

/// Installing restarts the app, so it must not cut into a game session or a transfer.
pub fn may_install_now(s: &AppState) -> bool {
    !shared_world_open(s) && !transfer_running(s)
}

// ---------------------------------------------------------------------------------------------- stored files

/// What the window needs to draw the Updates section and the bar.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UpdateStatus {
    pub mode: UpdateMode,
    /// The version that is running.
    pub version: String,
    /// A newer version that is downloaded and ready.
    pub ready: Option<String>,
    pub checking: bool,
    /// The player asked to restart, and the app waits for the game or a transfer to finish.
    pub waiting: bool,
    /// The result of the last check the player asked for.
    pub outcome: Option<Outcome>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    UpToDate,
    Ready,
    Failed,
}

fn mode_file(dir: &Path) -> PathBuf {
    dir.join("update-mode.json")
}
fn pending_dir(dir: &Path) -> PathBuf {
    dir.join("update")
}

pub fn load_mode(dir: &Path) -> UpdateMode {
    #[derive(Deserialize)]
    struct F {
        mode: UpdateMode,
    }
    std::fs::read(mode_file(dir)).ok().and_then(|b| serde_json::from_slice::<F>(&b).ok()).map(|f| f.mode).unwrap_or_default()
}

pub fn save_mode(dir: &Path, mode: UpdateMode) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(mode_file(dir), serde_json::json!({ "mode": mode }).to_string())
}

/// Keeps a downloaded installer and the feed entry it came from. The entry is written last: it marks the pair as complete.
pub fn save_pending(dir: &Path, feed_entry: &serde_json::Value, installer: &[u8]) -> std::io::Result<()> {
    let d = pending_dir(dir);
    discard_pending(dir);
    std::fs::create_dir_all(&d)?;
    let tmp = d.join("installer.part");
    std::fs::write(&tmp, installer)?;
    std::fs::rename(&tmp, d.join("installer.exe"))?;
    let tmp = d.join("feed.part");
    std::fs::write(&tmp, serde_json::to_vec(feed_entry)?)?;
    std::fs::rename(&tmp, d.join("feed.json"))
}

pub fn load_pending(dir: &Path) -> Option<(serde_json::Value, Vec<u8>)> {
    let d = pending_dir(dir);
    let entry = serde_json::from_slice(&std::fs::read(d.join("feed.json")).ok()?).ok()?;
    let installer = std::fs::read(d.join("installer.exe")).ok()?;
    Some((entry, installer))
}

pub fn discard_pending(dir: &Path) {
    let _ = std::fs::remove_dir_all(pending_dir(dir));
}

/// A check found no newer version: a version downloaded earlier is no longer offered (a release
/// was withdrawn), so it is dropped, from memory and disk, and never installed.
pub fn drop_withdrawn<T>(dir: &Path, pending: &mut Option<T>) {
    if pending.take().is_some() {
        discard_pending(dir);
    }
}

// ---------------------------------------------------------------------------------------------- the controller

struct Inner {
    mode: UpdateMode,
    pending: Option<Update>,
    checking: bool,
    want_restart: bool,
    outcome: Option<Outcome>,
    last_check: Option<Instant>,
}

pub struct UpdateCtl {
    app: AppHandle,
    dir: PathBuf,
    inner: Mutex<Inner>,
}

/// Updates run in release builds only (`DTS_UPDATES=1` turns them on in a debug build), never with the mock
/// backend, and never when `DTS_NO_UPDATES` is set.
pub fn enabled() -> bool {
    let on = |k: &str| std::env::var(k).map(|v| v == "1").unwrap_or(false);
    (!cfg!(debug_assertions) || on("DTS_UPDATES")) && !on("DTS_MOCK") && std::env::var_os("DTS_NO_UPDATES").is_none()
}

impl UpdateCtl {
    pub fn new(app: AppHandle, dir: PathBuf) -> Arc<Self> {
        let mode = load_mode(&dir);
        Arc::new(UpdateCtl {
            app,
            dir,
            inner: Mutex::new(Inner { mode, pending: None, checking: false, want_restart: false, outcome: None, last_check: None }),
        })
    }

    pub fn status(&self) -> UpdateStatus {
        let g = self.inner.lock().unwrap();
        UpdateStatus {
            mode: g.mode,
            version: self.app.package_info().version.to_string(),
            ready: g.pending.as_ref().map(|u| u.version.clone()),
            checking: g.checking,
            waiting: g.want_restart && g.pending.is_some(),
            outcome: g.outcome,
        }
    }

    fn emit(&self) {
        crate::shell::set_update_ready(&self.app, self.status().ready);
        let _ = self.app.emit(EVENT_UPDATE, self.status());
    }

    pub fn set_mode(&self, mode: UpdateMode) {
        let _ = save_mode(&self.dir, mode);
        self.inner.lock().unwrap().mode = mode;
        self.emit();
    }

    /// Picks up a version downloaded in an earlier run. A pair that no longer verifies or is no newer than the
    /// running version is deleted. Needs no network.
    pub fn restore_pending(&self) {
        let Some((entry, installer)) = load_pending(&self.dir) else {
            discard_pending(&self.dir);
            return;
        };
        let Ok(updater) = self.app.updater() else { return };
        match updater.restore_update(entry) {
            Ok(Some(update)) if update.verify(&installer).is_ok() => self.inner.lock().unwrap().pending = Some(update),
            _ => discard_pending(&self.dir),
        }
    }

    /// At app start, before the window opens: installs a downloaded version when the mode says so and nothing is
    /// in the way. Does not return when the installer has started.
    pub fn install_on_start(&self, state: &AppState) {
        let (mode, has) = {
            let g = self.inner.lock().unwrap();
            (g.mode, g.pending.is_some())
        };
        if has && installs_on_start(mode) && may_install_now(state) {
            self.install_pending();
        }
    }

    /// Starts the installer. On Windows the app exits as soon as it has started; if it fails, the download is discarded.
    fn install_pending(&self) {
        let Some(update) = self.inner.lock().unwrap().pending.clone() else { return };
        dts_core::applog::info(&format!("installing update {}", update.version));
        let result = match load_pending(&self.dir) {
            Some((_, installer)) => update.install(installer).map_err(|e| e.to_string()),
            None => Err("the downloaded installer is gone".to_string()),
        };
        match result {
            Ok(()) => self.app.restart(),
            Err(e) => {
                dts_core::applog::error(&format!("update {} not installed: {e}", update.version));
                discard_pending(&self.dir);
                let mut g = self.inner.lock().unwrap();
                g.pending = None;
                g.want_restart = false;
                drop(g);
                self.emit();
            }
        }
    }

    /// The player clicked "Restart now": install at once, or as soon as the game or the transfer is over.
    pub fn request_restart(&self, state: &AppState) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.pending.is_none() {
                return;
            }
            g.want_restart = true;
        }
        if may_install_now(state) {
            self.install_pending();
        } else {
            self.emit();
        }
    }

    /// The main window was shown: checks when the last check is more than an hour old.
    pub fn check_on_window_shown(self: &Arc<Self>) {
        if !enabled() {
            return;
        }
        let due = {
            let g = self.inner.lock().unwrap();
            check_due_on_show(g.mode, g.last_check.map(|t| t.elapsed()))
        };
        if due {
            let ctl = self.clone();
            tauri::async_runtime::spawn(async move { ctl.check(false).await });
        }
    }

    /// Asks the feed and, when there is a newer version, downloads it. `manual` records the result for the window.
    pub async fn check(&self, manual: bool) {
        {
            let mut g = self.inner.lock().unwrap();
            if g.checking {
                return;
            }
            g.checking = true;
            g.last_check = Some(Instant::now());
            if manual {
                g.outcome = None;
            }
        }
        self.emit();
        let result = self.fetch().await;
        {
            let mut g = self.inner.lock().unwrap();
            g.checking = false;
            match &result {
                Ok(true) => {
                    if manual {
                        g.outcome = Some(Outcome::Ready)
                    }
                }
                Ok(false) => {
                    if manual {
                        g.outcome = Some(Outcome::UpToDate)
                    }
                }
                Err(e) => {
                    dts_core::applog::warn(&format!("update check failed: {e}"));
                    if manual {
                        g.outcome = Some(Outcome::Failed)
                    }
                }
            }
        }
        self.emit();
    }

    /// Ok(true): a newer version is ready. Ok(false): none. Err: the check or the download failed.
    async fn fetch(&self) -> Result<bool, String> {
        let updater = self.app.updater_builder().timeout(REQUEST_TIMEOUT).build().map_err(|e| e.to_string())?;
        let found = updater.check().await.map_err(|e| e.to_string())?;
        let Some(update) = found else {
            drop_withdrawn(&self.dir, &mut self.inner.lock().unwrap().pending);
            return Ok(false);
        };
        if self.inner.lock().unwrap().pending.as_ref().is_some_and(|p| p.version == update.version) {
            return Ok(true);
        }
        // `download` verifies the signature; a broken download never reaches the disk.
        let installer = update.download(|_, _| {}, || {}).await.map_err(|e| e.to_string())?;
        save_pending(&self.dir, &update.raw_json, &installer).map_err(|e| {
            discard_pending(&self.dir);
            e.to_string()
        })?;
        let version = update.version.clone();
        dts_core::applog::info(&format!("update {version} downloaded"));
        self.inner.lock().unwrap().pending = Some(update);
        crate::shell::notify_update_ready(&self.app, &version);
        Ok(true)
    }
}

/// The background loop: the check at start and every 6 hours, and a restart the player asked for.
pub fn spawn(ctl: Arc<UpdateCtl>, backend: Arc<dyn Backend>) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FIRST_CHECK_DELAY).await;
        loop {
            let (mode, since, restart) = {
                let g = ctl.inner.lock().unwrap();
                (g.mode, g.last_check.map(|t| t.elapsed()), g.want_restart && g.pending.is_some())
            };
            if check_due(mode, since) {
                ctl.check(false).await;
            }
            if restart {
                let state = backend.get_state().await;
                if may_install_now(&state) {
                    ctl.install_pending();
                }
            }
            tokio::time::sleep(TICK).await;
        }
    });
}

// ---------------------------------------------------------------------------------------------- commands

#[tauri::command]
pub fn get_update_status(ctl: State<'_, Arc<UpdateCtl>>) -> UpdateStatus {
    ctl.status()
}

#[tauri::command]
pub fn set_update_mode(ctl: State<'_, Arc<UpdateCtl>>, mode: UpdateMode) -> UpdateStatus {
    ctl.set_mode(mode);
    ctl.status()
}

/// "Check now": works in every mode, because the player asked for it.
#[tauri::command]
pub async fn check_updates_now(ctl: State<'_, Arc<UpdateCtl>>) -> Result<UpdateStatus, ()> {
    if enabled() {
        ctl.check(true).await;
    } else {
        ctl.inner.lock().unwrap().outcome = Some(Outcome::Failed);
        ctl.emit();
    }
    Ok(ctl.status())
}

#[tauri::command]
pub async fn restart_now(ctl: State<'_, Arc<UpdateCtl>>, b: State<'_, BackendState>) -> Result<UpdateStatus, ()> {
    let state = b.0.get_state().await;
    ctl.request_restart(&state);
    Ok(ctl.status())
}

// ---------------------------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;

    const H: Duration = Duration::from_secs(3600);

    #[test]
    fn checks_at_start_and_every_six_hours() {
        for mode in [UpdateMode::Automatic, UpdateMode::TellMe] {
            assert!(check_due(mode, None), "first check at start");
            assert!(!check_due(mode, Some(5 * H + Duration::from_secs(3599))));
            assert!(check_due(mode, Some(6 * H)));
            assert!(check_due(mode, Some(30 * H)));
        }
    }

    #[test]
    fn window_shown_checks_after_an_hour() {
        for mode in [UpdateMode::Automatic, UpdateMode::TellMe] {
            assert!(check_due_on_show(mode, None));
            assert!(!check_due_on_show(mode, Some(H)));
            assert!(check_due_on_show(mode, Some(H + Duration::from_secs(1))));
        }
        assert!(!check_due_on_show(UpdateMode::Off, None));
        assert!(!check_due_on_show(UpdateMode::Off, Some(100 * H)));
    }

    #[test]
    fn off_never_checks() {
        assert!(!check_due(UpdateMode::Off, None));
        assert!(!check_due(UpdateMode::Off, Some(100 * H)));
    }

    #[test]
    fn only_automatic_installs_on_start() {
        assert!(installs_on_start(UpdateMode::Automatic));
        assert!(!installs_on_start(UpdateMode::TellMe));
        assert!(!installs_on_start(UpdateMode::Off));
    }

    fn world(id: &str, shared: bool, state: serde_json::Value) -> dts_api::WorldView {
        serde_json::from_value(serde_json::json!({
            "world": id, "name": id, "name_is_suggested": false, "site": "s", "site_title": "S", "slot": null, "crew": null,
            "shared": shared, "state": state, "last_played": null, "play_ticks": 0, "size": 0, "game_row": null,
            "game_version": null, "mods": [], "versions": [], "warnings": [], "fork": null
        }))
        .unwrap()
    }
    fn up() -> serde_json::Value {
        serde_json::json!({ "kind": "up_to_date" })
    }
    fn state(open: Option<&str>, worlds: Vec<dts_api::WorldView>) -> AppState {
        let mut s = AppState::default();
        s.game.open_world = open.map(String::from);
        s.worlds = worlds;
        s
    }

    #[test]
    fn installs_when_nothing_is_going_on() {
        assert!(may_install_now(&state(None, vec![])));
        assert!(may_install_now(&state(None, vec![world("a", true, up())])));
    }

    #[test]
    fn waits_while_a_shared_world_is_open() {
        let s = state(Some("a"), vec![world("a", true, up()), world("b", false, up())]);
        assert!(shared_world_open(&s));
        assert!(!may_install_now(&s));
        // a world only on this PC does not block
        let s = state(Some("b"), vec![world("a", true, up()), world("b", false, up())]);
        assert!(may_install_now(&s));
        // a world the app does not know yet counts as shared
        assert!(!may_install_now(&state(Some("new"), vec![world("a", true, up())])));
    }

    #[test]
    fn waits_during_a_transfer() {
        let sending = serde_json::json!({ "kind": "sending", "fraction": 0.3 });
        let receiving = serde_json::json!({ "kind": "receiving", "from": "Anna", "fraction": 0.5 });
        assert!(!may_install_now(&state(None, vec![world("a", true, up()), world("b", true, sending)])));
        assert!(!may_install_now(&state(None, vec![world("a", true, receiving)])));
        // waiting for the game is not a transfer
        let waiting = serde_json::json!({ "kind": "waiting_for_game", "from": "Anna" });
        assert!(may_install_now(&state(None, vec![world("a", true, waiting)])));
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dts-updates-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn mode_is_kept_and_defaults_to_automatic() {
        let d = temp("mode");
        assert_eq!(load_mode(&d), UpdateMode::Automatic);
        save_mode(&d, UpdateMode::TellMe).unwrap();
        assert_eq!(load_mode(&d), UpdateMode::TellMe);
        std::fs::write(mode_file(&d), "garbage").unwrap();
        assert_eq!(load_mode(&d), UpdateMode::Automatic);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn pending_download_round_trips_and_is_discarded() {
        let d = temp("pending");
        assert!(load_pending(&d).is_none());
        let entry = serde_json::json!({ "version": "0.2.0" });
        save_pending(&d, &entry, b"installer bytes").unwrap();
        let (e, b) = load_pending(&d).unwrap();
        assert_eq!(e, entry);
        assert_eq!(b, b"installer bytes");
        // a second download replaces the first
        save_pending(&d, &serde_json::json!({ "version": "0.3.0" }), b"x").unwrap();
        assert_eq!(load_pending(&d).unwrap().0["version"], "0.3.0");
        discard_pending(&d);
        assert!(load_pending(&d).is_none());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_downloaded_version_the_feed_no_longer_offers_is_dropped() {
        let dir = temp("withdrawn");
        save_pending(&dir, &serde_json::json!({ "version": "0.1.6" }), b"installer").unwrap();
        let mut pending = Some("0.1.6");
        drop_withdrawn(&dir, &mut pending);
        assert_eq!(pending, None);
        assert!(load_pending(&dir).is_none());
        // nothing downloaded: nothing to do
        let mut none: Option<&str> = None;
        drop_withdrawn(&dir, &mut none);
        assert_eq!(none, None);
    }

    #[test]
    fn half_written_download_is_not_loaded() {
        let d = temp("half");
        std::fs::create_dir_all(pending_dir(&d)).unwrap();
        std::fs::write(pending_dir(&d).join("installer.exe"), b"partial").unwrap();
        assert!(load_pending(&d).is_none(), "no feed entry: not complete");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn mode_names_on_the_wire() {
        assert_eq!(serde_json::to_string(&UpdateMode::TellMe).unwrap(), "\"tell_me\"");
        assert_eq!(serde_json::from_str::<UpdateMode>("\"off\"").unwrap(), UpdateMode::Off);
    }
}
