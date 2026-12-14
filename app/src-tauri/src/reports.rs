//! Problem and idea reports, and crash reports (`docs/design.md`, "Reports").
//!
//! - A report goes only when the player presses Send in "Report a problem or idea…", with the diagnostics they
//!   were shown (or none, if they unticked them).
//! - A Rust panic, or an uncaught error in the window's script, is written at once as a crash record in
//!   `<data>\crashes` (masked). At the next start "Crash reports" decides: ask (the default), send, or keep it on
//!   this PC only. A build without a Sentry DSN never sends and never asks.
//!
//! The decisions and the files are plain functions with unit tests; `sentry.rs` builds and posts the envelopes.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dts_api::{AppState, Language, StoreKind};
use dts_core::applog;
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::BackendState;
use crate::sentry::{self, AppInfo, CrashRecord, Endpoint, Feedback, Frame, ReportKind, SendError};

/// Lines of the app log a report's diagnostics carry, and a crash record.
pub const REPORT_LOG_LINES: usize = 200;
pub const CRASH_LOG_LINES: usize = 50;
/// Crash records are kept this long, and at most this many.
const KEEP_DAYS: i64 = 30;
const KEEP_RECORDS: usize = 20;
/// A session writes at most this many records; the same panic once.
const RECORDS_PER_SESSION: usize = 3;
/// What the dialog accepts.
pub const MAX_TEXT: usize = 4000;
pub const MAX_CONTACT: usize = 120;

// ---------------------------------------------------------------------------------------------- the app itself

pub fn app_info() -> AppInfo {
    AppInfo { version: env!("CARGO_PKG_VERSION").to_string(), build: build_kind().to_string(), os: windows_version() }
}

pub fn build_kind() -> &'static str {
    if cfg!(debug_assertions) {
        "dev"
    } else {
        "release"
    }
}

/// "Windows 11 24H2 (build 26100.4061)", from the registry. Windows 11 still calls itself 10 there; its builds start at 22000.
#[cfg(windows)]
pub fn windows_version() -> String {
    use winreg::enums::HKEY_LOCAL_MACHINE;
    let Ok(k) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion") else {
        return "Windows".into();
    };
    let build: String = k.get_value("CurrentBuild").unwrap_or_default();
    let ubr: Option<u32> = k.get_value("UBR").ok();
    let display: String = k.get_value("DisplayVersion").unwrap_or_default();
    let major = if build.parse::<u32>().unwrap_or(0) >= 22000 { "11" } else { "10" };
    let mut s = format!("Windows {major}");
    if !display.is_empty() {
        s.push(' ');
        s.push_str(&display);
    }
    if !build.is_empty() {
        s.push_str(&format!(" (build {build}{})", ubr.map(|u| format!(".{u}")).unwrap_or_default()));
    }
    s
}
#[cfg(not(windows))]
pub fn windows_version() -> String {
    std::env::consts::OS.to_string()
}

/// A report's ID, for the player to quote: 8 letters and digits (no I, L, O, U).
pub fn new_report_id() -> String {
    dts_core::util::crockford(&dts_core::util::random_bytes::<5>()).to_ascii_lowercase()
}

// ---------------------------------------------------------------------------------------------- the setting

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CrashMode {
    /// At the next start, show the record and ask.
    #[default]
    Ask,
    Always,
    /// Keep records on this PC only.
    Never,
}

fn mode_file(dir: &Path) -> PathBuf {
    dir.join("crash-reports.json")
}

pub fn load_mode(dir: &Path) -> CrashMode {
    #[derive(Deserialize)]
    struct F {
        mode: CrashMode,
    }
    std::fs::read(mode_file(dir)).ok().and_then(|b| serde_json::from_slice::<F>(&b).ok()).map(|f| f.mode).unwrap_or_default()
}

pub fn save_mode(dir: &Path, mode: CrashMode) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(mode_file(dir), serde_json::json!({ "mode": mode }).to_string())
}

/// What the start does with crash records left from earlier runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnStart {
    Nothing,
    Ask,
    Send,
}

pub fn on_start(mode: CrashMode, can_send: bool, records: usize) -> OnStart {
    match (mode, can_send && records > 0) {
        (_, false) | (CrashMode::Never, _) => OnStart::Nothing,
        (CrashMode::Ask, true) => OnStart::Ask,
        (CrashMode::Always, true) => OnStart::Send,
    }
}

// ---------------------------------------------------------------------------------------------- crash records

pub fn crash_dir(data: &Path) -> PathBuf {
    data.join("crashes")
}

/// Writes a record (masked) into `<data>\crashes`.
pub fn write_record(data: &Path, r: &CrashRecord) -> std::io::Result<PathBuf> {
    let dir = crash_dir(data);
    std::fs::create_dir_all(&dir)?;
    let stamp: String = r.at.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    let path = dir.join(format!("crash-{stamp}-{}.json", r.id));
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&mask_record(r.clone()))?)?;
    std::fs::rename(&tmp, &path)?;
    Ok(path)
}

/// Everything in a record that could name the PC or the player goes through the log's masking.
pub fn mask_record(mut r: CrashRecord) -> CrashRecord {
    r.message = applog::mask(&r.message);
    r.location = r.location.map(|l| applog::mask(&l));
    r.thread = r.thread.map(|t| applog::mask(&t));
    for f in &mut r.frames {
        f.function = applog::mask(&f.function);
        f.file = f.file.take().map(|x| applog::mask(&x));
    }
    r.log = r.log.iter().map(|l| applog::mask(l)).collect();
    r
}

/// The records waiting, oldest first. Records older than 30 days, beyond the newest 20, or unreadable are deleted.
pub fn pending_records(data: &Path) -> Vec<(PathBuf, CrashRecord)> {
    let dir = crash_dir(data);
    let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
    let cutoff = chrono::Utc::now() - chrono::Duration::days(KEEP_DAYS);
    let mut out = Vec::new();
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("json") {
            continue;
        }
        let r = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<CrashRecord>(&b).ok());
        let at = r.as_ref().and_then(|r| chrono::DateTime::parse_from_rfc3339(&r.at).ok());
        match (r, at) {
            (Some(r), Some(at)) if at > cutoff => out.push((p, r)),
            _ => {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    out.sort_by(|a, b| a.1.at.cmp(&b.1.at));
    while out.len() > KEEP_RECORDS {
        let (p, _) = out.remove(0);
        let _ = std::fs::remove_file(p);
    }
    out
}

pub fn delete_records(records: &[(PathBuf, CrashRecord)]) {
    for (p, _) in records {
        let _ = std::fs::remove_file(p);
    }
}

/// The records as the player reads them before sending: everything the crash report holds.
pub fn describe(records: &[CrashRecord]) -> String {
    let mut s = String::new();
    for r in records {
        if !s.is_empty() {
            s.push_str("\n\n");
        }
        let what = if r.fatal { "Crash" } else { "Error" };
        s.push_str(&format!("{what} {}, {} ({})\n", r.id, r.at.replace('T', " ").trim_end_matches('Z'), if r.source == "ui" { "in the window" } else { "in the app" }));
        s.push_str(&format!("Dirt Town Sync {} ({} build), {}\n", r.app.version, r.app.build, r.app.os));
        s.push_str(&format!("{}: {}\n", r.kind, r.message));
        if let Some(l) = &r.location {
            s.push_str(&format!("  at {l}\n"));
        }
        for f in r.frames.iter().rev() {
            let place = match (&f.file, f.line) {
                (Some(file), Some(line)) => format!(" ({file}:{line})"),
                (Some(file), None) => format!(" ({file})"),
                _ => String::new(),
            };
            s.push_str(&format!("  at {}{place}\n", f.function));
        }
        if !r.log.is_empty() {
            s.push_str(&format!("Last {} lines of the app log:\n", r.log.len()));
            for l in &r.log {
                s.push_str(l);
                s.push('\n');
            }
        }
    }
    s.trim_end().to_string()
}

/// Sends the records one by one, each deleted once it has gone; stops at the first that doesn't go.
/// Returns the IDs sent. Records are masked once more on the way (names learned since they were written).
pub async fn send_records(ep: &Endpoint, records: &[(PathBuf, CrashRecord)]) -> Result<Vec<String>, SendError> {
    let mut sent = Vec::new();
    for (path, r) in records {
        let r = mask_record(r.clone());
        sentry::send(ep, &r.app.version, sentry::crash_envelope(&r)).await?;
        let _ = std::fs::remove_file(path);
        applog::info(&format!("crash report {} sent", r.id));
        sent.push(r.id.clone());
    }
    Ok(sent)
}

/// One panic or script error this session: written unless it was seen already or the session wrote enough.
static SEEN: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn first_time(key: &str) -> bool {
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let seen = g.get_or_insert_with(HashSet::new);
    if seen.len() >= RECORDS_PER_SESSION || seen.contains(key) {
        return false;
    }
    seen.insert(key.to_string());
    true
}

/// The frames of a captured backtrace, caller first; the panic machinery and this hook left out.
pub fn frames_from_backtrace(text: &str) -> Vec<Frame> {
    let mut frames: Vec<Frame> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(at) = t.strip_prefix("at ") {
            if let Some(f) = frames.last_mut() {
                let (file, line) = sentry::split_location(Some(at));
                f.file = file;
                f.line = line;
            }
            continue;
        }
        let Some((n, function)) = t.split_once(": ") else { continue };
        if n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty() {
            let function = function.trim().to_string();
            let in_app = function.starts_with("dts_") || function.starts_with("dirttown_sync");
            frames.push(Frame { function, file: None, line: None, in_app });
        }
    }
    let machinery = ["std::backtrace", "std::panicking", "core::panicking", "std::panic", "rust_begin_unwind", "dirttown_sync::reports::", "std::sys::backtrace", "__rust"];
    // Innermost first in the text: drop the machinery on top, then reverse into Sentry's order.
    let start = frames.iter().position(|f| !machinery.iter().any(|m| f.function.starts_with(m) || f.function.contains("panic_hook"))).unwrap_or(frames.len());
    let mut frames: Vec<Frame> = frames.split_off(start);
    frames.truncate(60);
    frames.reverse();
    frames
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s.to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic without a message".into()
    }
}

/// A crash record for a panic.
pub fn panic_record(message: String, location: Option<String>, thread: Option<String>, backtrace: &str) -> CrashRecord {
    let fatal = thread.as_deref() == Some("main");
    CrashRecord {
        id: new_report_id(),
        at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        app: app_info(),
        source: "panic".into(),
        fatal,
        kind: "panic".into(),
        message,
        location,
        thread,
        frames: frames_from_backtrace(backtrace),
        log: applog::tail(CRASH_LOG_LINES),
    }
}

/// Writes a crash record for every panic, then lets the default hook print it as before.
pub fn install_panic_hook(data: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = panic_message(info.payload());
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()));
        if first_time(&format!("{message}@{location:?}")) {
            let thread = std::thread::current().name().map(String::from);
            let bt = std::backtrace::Backtrace::force_capture().to_string();
            let r = panic_record(message, location, thread, &bt);
            applog::error(&format!("panic: {} at {}", r.message, r.location.as_deref().unwrap_or("?")));
            if let Err(e) = write_record(&data, &r) {
                applog::error(&format!("could not write the crash record: {e}"));
            }
        }
        previous(info);
    }));
}

/// A crash record for an uncaught error in the window's script.
pub fn ui_record(message: &str, stack: &str) -> CrashRecord {
    let message: String = message.chars().take(1000).collect();
    let (kind, message) = match message.split_once(": ") {
        Some((k, m)) if !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric()) && k.ends_with("Error") => (k.to_string(), m.to_string()),
        _ => ("Error".to_string(), message.clone()),
    };
    // A script stack, innermost first: "at fn (url:line:col)" or "fn@url:line:col".
    let mut frames: Vec<Frame> = stack
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && *l != message && !l.ends_with(&message))
        .take(40)
        .map(|l| {
            let l = l.strip_prefix("at ").unwrap_or(l);
            let (function, place) = match l.rsplit_once(" (") {
                Some((f, p)) => (f.to_string(), Some(p.trim_end_matches(')').to_string())),
                None => match l.split_once('@') {
                    Some((f, p)) => (f.to_string(), Some(p.to_string())),
                    None => (l.to_string(), None),
                },
            };
            let (file, line) = sentry::split_location(place.as_deref());
            Frame { function, file, line, in_app: true }
        })
        .collect();
    frames.reverse();
    CrashRecord {
        id: new_report_id(),
        at: chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
        app: app_info(),
        source: "ui".into(),
        fatal: false,
        kind,
        message,
        location: None,
        thread: None,
        frames,
        log: applog::tail(CRASH_LOG_LINES),
    }
}

// ---------------------------------------------------------------------------------------------- diagnostics

fn yes_no(b: bool) -> &'static str {
    if b {
        "yes"
    } else {
        "no"
    }
}

fn language_name(l: Language) -> &'static str {
    match l {
        Language::En => "English",
        Language::De => "German",
    }
}

fn store_name(k: StoreKind) -> &'static str {
    match k {
        StoreKind::Cloudflare => "Cloudflare",
        StoreKind::OneDrive => "OneDrive",
        StoreKind::Dropbox => "Dropbox",
        StoreKind::GoogleDrive => "Google Drive",
        StoreKind::Folder => "folder",
    }
}

/// The diagnostics a report carries, in English for the maintainer. No names, no paths, no IDs: counts and
/// versions, the settings, and the last lines of the app log (masked).
pub fn diagnostics(app: &AppInfo, s: &AppState, updates: &str, crash: CrashMode, log: &[String]) -> String {
    let mut d = String::new();
    d.push_str(&format!("Dirt Town Sync {} ({} build)\n", app.version, app.build));
    d.push_str(&format!("{}\n", app.os));
    let lang = s.settings.language.unwrap_or(s.language);
    d.push_str(&format!("App language: {}{}\n", language_name(lang), if s.settings.language.is_none() { " (follows Windows)" } else { "" }));
    if s.game.found {
        d.push_str(&format!(
            "Game: found; Dirt Town {}; Steam build {}; game language {}; running: {}; update waiting in Steam: {}; mods: {}\n",
            s.game.version.as_deref().unwrap_or("version not known yet"),
            s.game.steam_build.map(|b| b.to_string()).unwrap_or_else(|| "not known".into()),
            s.game.language.map(language_name).unwrap_or("not known"),
            yes_no(s.game.running),
            yes_no(s.game.update_waiting),
            s.game.mods.len()
        ));
    } else {
        d.push_str("Game: not found\n");
    }
    let mut kinds: Vec<&str> = s.crews.iter().map(|c| store_name(c.kind)).collect();
    kinds.sort();
    d.push_str(&format!("Crews: {}{}\n", s.crews.len(), if kinds.is_empty() { String::new() } else { format!(" ({})", kinds.join(", ")) }));
    let managers = s.crews.iter().filter(|c| c.me_manager).count();
    let members: usize = s.crews.iter().map(|c| c.members.len()).sum();
    let diffs: usize = s.crews.iter().map(|c| c.differences.len()).sum();
    d.push_str(&format!("Crew members in all: {members}; manager in {managers}; differences in game or mods: {diffs}\n"));
    let shared = s.worlds.iter().filter(|w| w.shared).count();
    d.push_str(&format!("Worlds: {}, {shared} shared\n", s.worlds.len()));
    d.push_str(&format!("Start with Windows: {}\n", if s.settings.start_with_system { "on" } else { "off" }));
    d.push_str(&format!("Share new games automatically: {}\n", if s.settings.share_new_automatically { "on" } else { "off" }));
    d.push_str(&format!("Updates: {updates}\n"));
    d.push_str(&format!(
        "Crash reports: {}\n",
        match crash {
            CrashMode::Ask => "ask after a crash",
            CrashMode::Always => "always send",
            CrashMode::Never => "never",
        }
    ));
    d.push_str(&format!("\nLast {} lines of the app log:\n", log.len()));
    for l in log {
        d.push_str(l);
        d.push('\n');
    }
    d.trim_end().to_string()
}

// ---------------------------------------------------------------------------------------------- the controller

pub struct Reports {
    data: PathBuf,
    endpoint: Option<Endpoint>,
    mode: Mutex<CrashMode>,
}

/// What the window needs to draw the report item and the Crash reports setting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ReportInfo {
    /// This build can send (it has a DSN, and it isn't the mock).
    pub can_send: bool,
    pub crash_mode: CrashMode,
}

/// The question at start: the records, as text.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrashQuestion {
    /// At least one record is from a crash; otherwise the app carried on after an error.
    pub fatal: bool,
    pub text: String,
}

impl Reports {
    pub fn new(data: PathBuf, endpoint: Option<Endpoint>) -> Arc<Self> {
        let mode = load_mode(&data);
        Arc::new(Reports { data, endpoint, mode: Mutex::new(mode) })
    }

    /// The endpoint the app uses: the built-in one, never with the mock backend.
    pub fn app_endpoint() -> Option<Endpoint> {
        if std::env::var("DTS_MOCK").map(|v| v == "1").unwrap_or(false) {
            return None;
        }
        Endpoint::built_in()
    }

    pub fn info(&self) -> ReportInfo {
        ReportInfo { can_send: self.endpoint.is_some(), crash_mode: self.mode() }
    }

    pub fn mode(&self) -> CrashMode {
        *self.mode.lock().unwrap()
    }

    pub fn set_mode(&self, mode: CrashMode) {
        let _ = save_mode(&self.data, mode);
        *self.mode.lock().unwrap() = mode;
        applog::info(&format!("crash reports: {mode:?}"));
    }

    /// What to do at start with records from earlier runs.
    pub fn start_action(&self) -> OnStart {
        let n = pending_records(&self.data).len();
        if n > 0 {
            applog::info(&format!("{n} crash records from earlier runs"));
        }
        on_start(self.mode(), self.endpoint.is_some(), n)
    }

    /// The question the window asks at start, when the setting is Ask.
    pub fn question(&self) -> Option<CrashQuestion> {
        if on_start(self.mode(), self.endpoint.is_some(), 1) != OnStart::Ask {
            return None;
        }
        let records: Vec<CrashRecord> = pending_records(&self.data).into_iter().map(|(_, r)| mask_record(r)).collect();
        if records.is_empty() {
            return None;
        }
        Some(CrashQuestion { fatal: records.iter().any(|r| r.fatal), text: describe(&records) })
    }

    /// Send, or don't: either way the question isn't asked again for these records.
    pub async fn answer(&self, send: bool) -> Result<Vec<String>, SendError> {
        let records = pending_records(&self.data);
        if !send {
            delete_records(&records);
            applog::info(&format!("{} crash records not sent (the player said no)", records.len()));
            return Ok(Vec::new());
        }
        let ep = self.endpoint.as_ref().ok_or(SendError::NotSetUp)?;
        let r = send_records(ep, &records).await;
        if let Err(e) = &r {
            applog::warn(&format!("crash report not sent: {e}"));
        }
        r
    }

    /// "Always send": the records from earlier runs go at start, without a word.
    pub async fn send_waiting(&self) {
        let Some(ep) = &self.endpoint else { return };
        if self.mode() != CrashMode::Always {
            return;
        }
        if let Err(e) = send_records(ep, &pending_records(&self.data)).await {
            applog::warn(&format!("crash reports not sent at start: {e}"));
        }
    }

    pub fn record_ui_error(&self, message: &str, stack: &str) {
        if !first_time(&format!("ui:{message}")) {
            return;
        }
        let r = ui_record(message, stack);
        applog::error(&format!("error in the window: {}", r.message));
        if let Err(e) = write_record(&self.data, &r) {
            applog::error(&format!("could not write the crash record: {e}"));
        }
    }

    /// Sends a problem or idea; returns its report ID.
    pub async fn send_feedback(&self, kind: ReportKind, text: &str, contact: &str, diagnostics: Option<&str>) -> Result<String, SendError> {
        let ep = self.endpoint.as_ref().ok_or(SendError::NotSetUp)?;
        let id = new_report_id();
        let f = Feedback {
            id: id.clone(),
            kind,
            text: text.chars().take(MAX_TEXT).collect(),
            contact: contact.chars().take(MAX_CONTACT).collect(),
            // what the dialog showed, masked once more on the way
            diagnostics: diagnostics.map(|d| d.lines().map(applog::mask).collect::<Vec<_>>().join("\n")),
        };
        let app = app_info();
        match sentry::send(ep, &app.version, sentry::feedback_envelope(&app, &f)).await {
            Ok(()) => {
                applog::info(&format!("report {id} sent ({kind:?}, diagnostics: {})", yes_no(diagnostics.is_some())));
                Ok(id)
            }
            Err(e) => {
                applog::warn(&format!("report not sent: {e}"));
                Err(e)
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- commands

#[tauri::command]
pub fn report_info(r: State<'_, Arc<Reports>>) -> ReportInfo {
    r.info()
}

#[tauri::command]
pub fn set_crash_mode(r: State<'_, Arc<Reports>>, mode: CrashMode) -> ReportInfo {
    r.set_mode(mode);
    r.info()
}

/// The diagnostics exactly as a report would carry them (the dialog shows them; Copy diagnostics copies them).
#[tauri::command]
pub async fn report_diagnostics(r: State<'_, Arc<Reports>>, b: State<'_, BackendState>, u: State<'_, Arc<crate::updates::UpdateCtl>>) -> Result<String, ()> {
    let state = b.0.get_state().await;
    let updates = match u.status().mode {
        crate::updates::UpdateMode::Automatic => "automatic",
        crate::updates::UpdateMode::TellMe => "tell me only",
        crate::updates::UpdateMode::Off => "off",
    };
    Ok(diagnostics(&app_info(), &state, updates, r.mode(), &applog::tail(REPORT_LOG_LINES)))
}

#[tauri::command]
pub async fn send_report(r: State<'_, Arc<Reports>>, kind: ReportKind, text: String, contact: String, diagnostics: Option<String>) -> Result<String, SendError> {
    let r = r.inner().clone();
    r.send_feedback(kind, &text, &contact, diagnostics.as_deref()).await
}

#[tauri::command]
pub fn crash_question(r: State<'_, Arc<Reports>>) -> Option<CrashQuestion> {
    r.question()
}

#[tauri::command]
pub async fn answer_crash(r: State<'_, Arc<Reports>>, send: bool) -> Result<Vec<String>, SendError> {
    let r = r.inner().clone();
    r.answer(send).await
}

#[tauri::command]
pub fn record_ui_error(r: State<'_, Arc<Reports>>, message: String, stack: String) {
    r.record_ui_error(&message, &stack);
}

// ---------------------------------------------------------------------------------------------- tests

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sentry::tests::parse_envelope;
    use serde_json::Value;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// A stand-in for Sentry on this PC: records each request (headers, body) and answers with `status`.
    struct FakeSentry {
        dsn: String,
        got: Arc<Mutex<Vec<(String, Vec<u8>)>>>,
    }

    async fn fake_sentry(status: u16) -> FakeSentry {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let got: Arc<Mutex<Vec<(String, Vec<u8>)>>> = Arc::new(Mutex::new(Vec::new()));
        let g = got.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { break };
                let g = g.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 8192];
                    let (head, body) = loop {
                        let n = sock.read(&mut chunk).await.unwrap();
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            let head = String::from_utf8_lossy(&buf[..i]).to_string();
                            let len: usize = head
                                .lines()
                                .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                                .unwrap_or(0);
                            while buf.len() < i + 4 + len {
                                let n = sock.read(&mut chunk).await.unwrap();
                                buf.extend_from_slice(&chunk[..n]);
                            }
                            break (head, buf[i + 4..i + 4 + len].to_vec());
                        }
                    };
                    g.lock().unwrap().push((head, body));
                    let reply = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{{}}");
                    let _ = sock.write_all(reply.as_bytes()).await;
                });
            }
        });
        FakeSentry { dsn: format!("http://testkey@127.0.0.1:{port}/42"), got }
    }

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dts-reports-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn report_ids_are_eight_letters_and_digits() {
        let a = new_report_id();
        assert_eq!(a.len(), 8);
        assert!(a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()), "{a}");
        assert_ne!(a, new_report_id());
    }

    #[test]
    fn crash_mode_is_kept_and_defaults_to_ask() {
        let d = temp("mode");
        assert_eq!(load_mode(&d), CrashMode::Ask);
        save_mode(&d, CrashMode::Never).unwrap();
        assert_eq!(load_mode(&d), CrashMode::Never);
        std::fs::write(mode_file(&d), "garbage").unwrap();
        assert_eq!(load_mode(&d), CrashMode::Ask);
        assert_eq!(serde_json::to_string(&CrashMode::Always).unwrap(), "\"always\"");
    }

    #[test]
    fn what_the_start_does() {
        assert_eq!(on_start(CrashMode::Ask, true, 1), OnStart::Ask);
        assert_eq!(on_start(CrashMode::Always, true, 2), OnStart::Send);
        assert_eq!(on_start(CrashMode::Never, true, 2), OnStart::Nothing);
        // nothing to send, or nowhere to send it: no question
        assert_eq!(on_start(CrashMode::Ask, true, 0), OnStart::Nothing);
        assert_eq!(on_start(CrashMode::Ask, false, 3), OnStart::Nothing);
        assert_eq!(on_start(CrashMode::Always, false, 3), OnStart::Nothing);
    }

    #[test]
    fn backtrace_frames_leave_out_the_panic_machinery() {
        let bt = "   0: std::backtrace_rs::backtrace::trace\n   1: std::backtrace::Backtrace::force_capture\n   2: dirttown_sync::reports::install_panic_hook::{{closure}}\n             at C:\\Users\\Someone\\dts\\app\\src-tauri\\src\\reports.rs:300:20\n   3: std::panicking::rust_panic_with_hook\n   4: dts_core::engine::Engine::step\n             at .\\crates\\core\\src\\engine.rs:1010:9\n   5: tokio::runtime::task::harness::poll_future\n   6: <unknown>\n";
        let f = frames_from_backtrace(bt);
        assert_eq!(f.len(), 3);
        assert_eq!(f[2].function, "dts_core::engine::Engine::step");
        assert_eq!(f[2].file.as_deref(), Some(r".\crates\core\src\engine.rs"));
        assert_eq!(f[2].line, Some(1010));
        assert!(f[2].in_app);
        assert!(!f[1].in_app);
        assert_eq!(f[0].function, "<unknown>");
    }

    #[test]
    fn records_are_masked_when_written() {
        let d = temp("masked");
        let mut r = crate::sentry::tests::record();
        r.message = r"could not open C:\Users\Someone\AppData\Roaming\Dirt Town\123456789\saves\x.save".into();
        r.frames[0].file = Some(r"C:\Users\Someone\.cargo\registry\src\tokio\src\lib.rs".into());
        r.log = vec!["crew 7K3M0QX2Z9V1B4C8N6P5R2T0WY at dts-crew-ab12cd34.a.workers.dev".into()];
        write_record(&d, &r).unwrap();
        let (_, back) = pending_records(&d).remove(0);
        assert_eq!(back.message, r"could not open %USERPROFILE%\AppData\Roaming\Dirt Town\<account>\saves\x.save");
        assert_eq!(back.frames[0].file.as_deref(), Some(r"%USERPROFILE%\.cargo\registry\src\tokio\src\lib.rs"));
        assert_eq!(back.log, vec!["crew <id> at <crew-host>".to_string()]);
        let text = std::fs::read_to_string(std::fs::read_dir(crash_dir(&d)).unwrap().next().unwrap().unwrap().path()).unwrap();
        assert!(!text.contains("Someone") && !text.contains("123456789"), "{text}");
    }

    #[test]
    fn old_and_surplus_records_are_dropped() {
        let d = temp("prune");
        let mut old = crate::sentry::tests::record();
        old.at = "2020-01-01T00:00:00Z".into();
        old.id = "oldoldol".into();
        write_record(&d, &old).unwrap();
        std::fs::write(crash_dir(&d).join("crash-broken.json"), "{").unwrap();
        for i in 0..22 {
            let mut r = crate::sentry::tests::record();
            r.at = (chrono::Utc::now() - chrono::Duration::minutes(30 - i)).format("%Y-%m-%dT%H:%M:%SZ").to_string();
            r.id = format!("rec{i:05}");
            write_record(&d, &r).unwrap();
        }
        let p = pending_records(&d);
        assert_eq!(p.len(), KEEP_RECORDS);
        assert_eq!(p[0].1.id, "rec00002", "the oldest two of 22 went");
        assert_eq!(std::fs::read_dir(crash_dir(&d)).unwrap().count(), KEEP_RECORDS);
    }

    #[test]
    fn ui_errors_become_records() {
        let r = ui_record("TypeError: x is undefined", "TypeError: x is undefined\n    at show (http://tauri.localhost/assets/index.js:1:200)\n    at click (http://tauri.localhost/assets/index.js:1:90)");
        assert_eq!(r.kind, "TypeError");
        assert_eq!(r.message, "x is undefined");
        assert_eq!(r.source, "ui");
        assert!(!r.fatal);
        assert_eq!(r.frames.len(), 2);
        assert_eq!(r.frames[1].function, "show");
        assert_eq!(r.frames[1].file.as_deref(), Some("http://tauri.localhost/assets/index.js"));
        assert_eq!(r.frames[1].line, Some(1));
    }

    #[test]
    fn diagnostics_say_versions_counts_and_settings_but_no_names() {
        let mut s = AppState::default();
        s.me = "Annabel".into();
        s.game.found = true;
        s.game.version = Some("0.2.0".into());
        s.game.steam_build = Some(21000000);
        s.game.account_id = Some("123456789".into());
        s.game.saves_folder = Some(r"C:\Users\Someone\AppData\Roaming\Dirt Town\123456789\saves".into());
        s.settings.share_new_automatically = true;
        let app = AppInfo { version: "0.1.7".into(), build: "release".into(), os: "Windows 11 24H2 (build 26100.4061)".into() };
        let d = diagnostics(&app, &s, "automatic", CrashMode::Ask, &["2026-12-14T10:00:00Z INFO game started".into()]);
        assert!(d.starts_with("Dirt Town Sync 0.1.7 (release build)\nWindows 11 24H2 (build 26100.4061)\n"), "{d}");
        assert!(d.contains("Game: found; Dirt Town 0.2.0; Steam build 21000000;"), "{d}");
        assert!(d.contains("Crews: 0\n"), "{d}");
        assert!(d.contains("Share new games automatically: on"), "{d}");
        assert!(d.contains("Updates: automatic\nCrash reports: ask after a crash"), "{d}");
        assert!(d.ends_with("Last 1 lines of the app log:\n2026-12-14T10:00:00Z INFO game started"), "{d}");
        for leak in ["Annabel", "123456789", "Someone", "saves"] {
            assert!(!d.contains(leak), "{leak} in {d}");
        }
    }

    #[tokio::test]
    async fn a_report_reaches_the_fake_sentry() {
        let fake = fake_sentry(200).await;
        let d = temp("feedback");
        let reports = Reports::new(d.clone(), Endpoint::parse(&fake.dsn));
        assert!(reports.info().can_send);
        let diag = r"Dirt Town Sync 0.1.7
a line with C:\Users\Someone\x and crew 7K3M0QX2Z9V1B4C8N6P5R2T0WY";
        let id = reports.send_feedback(ReportKind::Problem, "It broke", "anna@example.org", Some(diag)).await.unwrap();
        assert_eq!(id.len(), 8);
        let got = fake.got.lock().unwrap().clone();
        assert_eq!(got.len(), 1);
        let (head, body) = &got[0];
        assert!(head.starts_with("POST /api/42/envelope/ HTTP/1.1"), "{head}");
        let h = head.to_ascii_lowercase();
        assert!(h.contains("content-type: application/x-sentry-envelope"), "{head}");
        assert!(h.contains("x-sentry-auth: sentry sentry_version=7, sentry_client=dirttown-sync/"), "{head}");
        assert!(h.contains("sentry_key=testkey"), "{head}");
        let (_, items) = parse_envelope(body);
        let e: Value = serde_json::from_slice(&items[0].1).unwrap();
        assert_eq!(e["tags"]["report"], id.as_str());
        assert_eq!(e["user"]["ip_address"], Value::Null);
        let diag_sent = String::from_utf8(items[1].1.clone()).unwrap();
        assert_eq!(diag_sent, "Dirt Town Sync 0.1.7\na line with %USERPROFILE%\\x and crew <id>");
    }

    #[tokio::test]
    async fn refused_and_unreachable_reports_say_so() {
        let fake = fake_sentry(403).await;
        let reports = Reports::new(temp("refused"), Endpoint::parse(&fake.dsn));
        assert_eq!(reports.send_feedback(ReportKind::Idea, "x", "", None).await, Err(SendError::Refused { status: 403 }));
        let fake = fake_sentry(503).await;
        let reports = Reports::new(temp("busy"), Endpoint::parse(&fake.dsn));
        assert_eq!(reports.send_feedback(ReportKind::Idea, "x", "", None).await, Err(SendError::Busy { status: 503 }));
        // nothing listens on this port
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let reports = Reports::new(temp("nobody"), Endpoint::parse(&format!("http://k@127.0.0.1:{port}/1")));
        assert_eq!(reports.send_feedback(ReportKind::Idea, "x", "", None).await, Err(SendError::NoConnection));
        // no DSN in this build
        let reports = Reports::new(temp("none"), None);
        assert!(!reports.info().can_send);
        assert_eq!(reports.send_feedback(ReportKind::Idea, "x", "", None).await, Err(SendError::NotSetUp));
    }

    /// A panic writes a record; the next start asks (Ask), sends (Always) or keeps it (Never); the fake Sentry sees
    /// exactly what was sent.
    #[tokio::test]
    async fn crash_flow_panic_record_next_start() {
        let d = temp("crash-flow");
        install_panic_hook(d.clone());
        fn boom() -> u32 {
            let v: Vec<u32> = Vec::new();
            v[3]
        }
        let r = std::thread::Builder::new().name("main".into()).spawn(boom).unwrap().join();
        assert!(r.is_err());
        // the same panic again in this session: not written twice
        let _ = std::thread::Builder::new().name("main".into()).spawn(boom).unwrap().join();
        let _ = std::panic::take_hook();
        let records = pending_records(&d);
        assert_eq!(records.len(), 1, "one record for one panic");
        let rec = &records[0].1;
        assert!(rec.fatal, "a panic on the main thread ends the app");
        assert!(rec.message.contains("index out of bounds"), "{}", rec.message);
        assert!(rec.location.as_deref().unwrap_or("").contains("reports.rs"), "{:?}", rec.location);

        // Never: kept on this PC, nothing asked, nothing sent
        let fake = fake_sentry(200).await;
        save_mode(&d, CrashMode::Never).unwrap();
        let reports = Reports::new(d.clone(), Endpoint::parse(&fake.dsn));
        assert_eq!(reports.start_action(), OnStart::Nothing);
        assert_eq!(reports.question(), None);
        reports.send_waiting().await;
        assert!(fake.got.lock().unwrap().is_empty());
        assert_eq!(pending_records(&d).len(), 1);

        // Ask: the question shows the record; Don't send deletes it unsent
        reports.set_mode(CrashMode::Ask);
        assert_eq!(reports.start_action(), OnStart::Ask);
        let q = reports.question().unwrap();
        assert!(q.fatal);
        assert!(q.text.starts_with(&format!("Crash {}", rec.id)), "{}", q.text);
        assert!(q.text.contains("index out of bounds"));
        let kept = std::fs::read(&records[0].0).unwrap();
        assert_eq!(reports.answer(false).await, Ok(vec![]));
        assert!(fake.got.lock().unwrap().is_empty());
        assert!(pending_records(&d).is_empty());
        assert_eq!(reports.question(), None, "not asked again");

        // Ask, then Send: it reaches Sentry as an event and is deleted
        std::fs::write(&records[0].0, &kept).unwrap();
        assert_eq!(reports.answer(true).await, Ok(vec![rec.id.clone()]));
        assert!(pending_records(&d).is_empty());
        {
            let got = fake.got.lock().unwrap();
            assert_eq!(got.len(), 1);
            let (_, items) = parse_envelope(&got[0].1);
            assert_eq!(items[0].0["type"], "event");
            let e: Value = serde_json::from_slice(&items[0].1).unwrap();
            assert_eq!(e["level"], "fatal");
            assert_eq!(e["tags"]["report"], rec.id.as_str());
            assert!(e["exception"]["values"][0]["value"].as_str().unwrap().contains("index out of bounds"));
        }

        // Always: sent at start without a question
        std::fs::write(&records[0].0, &kept).unwrap();
        reports.set_mode(CrashMode::Always);
        assert_eq!(reports.start_action(), OnStart::Send);
        assert_eq!(reports.question(), None);
        reports.send_waiting().await;
        assert_eq!(fake.got.lock().unwrap().len(), 2);
        assert!(pending_records(&d).is_empty());

        // Send that fails: the record stays, to be asked about again
        std::fs::write(&records[0].0, &kept).unwrap();
        let down = Reports::new(d.clone(), Endpoint::parse("http://k@127.0.0.1:9/1"));
        down.set_mode(CrashMode::Ask);
        assert!(down.answer(true).await.is_err());
        assert_eq!(pending_records(&d).len(), 1);
        assert!(down.question().is_some());
    }
}
