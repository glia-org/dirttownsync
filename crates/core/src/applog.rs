//! The app's own log: `dirttown-sync.log` in the app data folder, about 1 MB, with one previous file
//! (`dirttown-sync.prev.log`). Info level: start, crew checks, transfers, placements, errors.
//!
//! Every line is masked when it is written ([`mask`]) and again when it is read for a report ([`tail`]):
//! the Windows user folder, Steam account numbers, the app's IDs, crew Worker hosts, invite codes and keys,
//! and the Steam names and world names this PC has seen. Callers never log invite codes, device keys, setup
//! secrets or Cloudflare tokens; the masking is the second line of defence, not the first.

use std::collections::BTreeSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, OnceLock, RwLock};

use regex::Regex;

pub const FILE: &str = "dirttown-sync.log";
pub const PREV: &str = "dirttown-sync.prev.log";
/// The current file is moved to [`PREV`] when the next line would take it past this size.
pub const MAX_BYTES: u64 = 1_000_000;

static DIR: OnceLock<PathBuf> = OnceLock::new();
/// Held while a line is written, so a file is moved to [`PREV`] by one writer at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// Exact strings to mask, with their stand-in: Steam names, world names, the Steam account number.
static KNOWN: RwLock<BTreeSet<(String, &'static str)>> = RwLock::new(BTreeSet::new());

/// Starts writing into `dir`, once per process. Until this is called (tests, tools), logging does nothing.
pub fn init(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let _ = DIR.set(dir.to_path_buf());
}

/// The folder the log is written to, once [`init`] has run.
pub fn dir() -> Option<&'static Path> {
    DIR.get().map(|p| p.as_path())
}

pub fn info(msg: &str) {
    write("INFO", msg);
}
pub fn warn(msg: &str) {
    write("WARN", msg);
}
pub fn error(msg: &str) {
    write("ERROR", msg);
}

fn write(level: &str, msg: &str) {
    let line = format!("{} {level} {}\n", chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ"), mask(msg).replace('\n', " | "));
    if cfg!(debug_assertions) {
        eprint!("{line}");
    }
    let Some(dir) = DIR.get() else { return };
    let _w = WRITING.lock().unwrap_or_else(|e| e.into_inner());
    append(dir, &line);
}

/// Appends one line, moving a full file to [`PREV`] first. Failures are ignored: the log must never stop the app.
fn append(dir: &Path, line: &str) {
    let path = dir.join(FILE);
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if size > 0 && size + line.len() as u64 > MAX_BYTES {
        let _ = std::fs::rename(&path, dir.join(PREV));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = f.write_all(line.as_bytes());
    }
}

/// The last `n` lines (the previous file's end first when the current one is short), masked again.
pub fn tail(n: usize) -> Vec<String> {
    let Some(dir) = DIR.get() else { return Vec::new() };
    tail_in(dir, n)
}

pub fn tail_in(dir: &Path, n: usize) -> Vec<String> {
    let read = |name: &str| std::fs::read(dir.join(name)).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let (prev, cur) = (read(PREV), read(FILE));
    let mut lines: Vec<&str> = prev.lines().chain(cur.lines()).filter(|l| !l.is_empty()).collect();
    if lines.len() > n {
        lines.drain(..lines.len() - n);
    }
    lines.into_iter().map(mask).collect()
}

/// A Steam name this PC has seen (its own or a crew member's): masked as `<name>` from now on.
pub fn note_name(name: &str) {
    note(name, "<name>");
}
/// A world name (the player may have typed it): masked as `<world>`.
pub fn note_world(name: &str) {
    note(name, "<world>");
}
/// This PC's Steam account number (the game's account folder): masked as `<account>`.
pub fn note_account(id: &str) {
    note(id, "<account>");
}

fn note(s: &str, stand_in: &'static str) {
    let s = s.trim();
    // Too short to mask without hitting other words, or a word the stand-ins themselves use.
    if s.chars().count() < 2 || STAND_IN_WORDS.contains(&s.to_ascii_lowercase().as_str()) {
        return;
    }
    let entry = (s.to_string(), stand_in);
    if !KNOWN.read().unwrap_or_else(|e| e.into_inner()).contains(&entry) {
        KNOWN.write().unwrap_or_else(|e| e.into_inner()).insert(entry);
    }
}

const STAND_IN_WORDS: &[&str] = &["id", "account", "name", "world", "crew-host", "secret", "path", "user", "userprofile", "username"];

struct Rules {
    link_secret: Regex,
    folder_path: Regex,
    bearer: Regex,
    long_token: Regex,
    user_folder: Regex,
    workers_host: Regex,
    steam_id64: Regex,
    account_folder: Regex,
    app_id: Regex,
    long_number: Regex,
}

static RULES: LazyLock<Rules> = LazyLock::new(|| Rules {
    // dirttown-sync://join/...#<code> and the invite web page's https://.../join#<code>
    link_secret: Regex::new(r"(?i)(join[^\s#]*)#[^\s\x22'<>]+").unwrap(),
    folder_path: Regex::new(r"(?i)(join/folder\?path=)[^#\s\x22'<>]*").unwrap(),
    bearer: Regex::new(r"(?i)\b(bearer)\s+[^\s\x22',;]+").unwrap(),
    // Cloudflare tokens (40), account IDs (32 hex), device keys, hashes: any long unbroken run of token characters
    long_token: Regex::new(r"[A-Za-z0-9_\-]{32,}").unwrap(),
    // C:\Users\<name>, C:/Users/<name>, \\?\C:\Users\<name>, /mnt/c/Users/<name>, /home/<name>
    user_folder: Regex::new(r"(?i)(?:\b[a-z]:[\\/]+users[\\/]+[^\\/\s\x22':*?<>|]+)|(?:/mnt/[a-z]/users/[^/\s\x22']+)|(?:/home/[^/\s\x22']+)").unwrap(),
    workers_host: Regex::new(r"(?i)\b[a-z0-9\-]+(?:\.[a-z0-9\-]+)*\.workers\.dev\b").unwrap(),
    steam_id64: Regex::new(r"\b7656119\d{10}\b").unwrap(),
    // %APPDATA%\Dirt Town\<account number>\ (also under Proton's prefix)
    account_folder: Regex::new(r"(?i)(Dirt Town[\\/]+)\d+").unwrap(),
    // device, world and crew IDs: 26 Crockford base32 characters
    app_id: Regex::new(r"\b[0-9A-HJKMNP-TV-Z]{26}\b").unwrap(),
    // Steam lobby IDs and other 64-bit numbers
    long_number: Regex::new(r"\b\d{15,}\b").unwrap(),
});

/// Masks one text for the log or a report. See the module comment for what goes.
pub fn mask(s: &str) -> String {
    let r = &*RULES;
    let mut out = r.link_secret.replace_all(s, "${1}#<secret>").into_owned();
    out = r.folder_path.replace_all(&out, "${1}<path>").into_owned();
    out = r.bearer.replace_all(&out, "${1} <secret>").into_owned();
    out = mask_user_folder(&out);
    out = r.workers_host.replace_all(&out, "<crew-host>").into_owned();
    out = r.steam_id64.replace_all(&out, "<account>").into_owned();
    out = r.account_folder.replace_all(&out, "${1}<account>").into_owned();
    out = r.app_id.replace_all(&out, "<id>").into_owned();
    out = r.long_token.replace_all(&out, "<secret>").into_owned();
    out = r.long_number.replace_all(&out, "<id>").into_owned();
    let mut known: Vec<(String, &'static str)> = KNOWN.read().unwrap_or_else(|e| e.into_inner()).iter().cloned().collect();
    // Longest first, so "Anna Lena" goes before "Anna".
    known.sort_by_key(|(k, _)| std::cmp::Reverse(k.chars().count()));
    for (k, stand_in) in known {
        out = replace_word(&out, &k, stand_in);
    }
    out
}

/// The user folder as Windows names it, then any other user folder by its shape; the Windows user name where it
/// is a folder elsewhere (`D:\Games\<name>\`).
fn mask_user_folder(s: &str) -> String {
    let mut out = s.to_string();
    for var in ["USERPROFILE", "HOME"] {
        if let Ok(home) = std::env::var(var) {
            if home.len() > 3 {
                out = replace_ci(&out, &home, "%USERPROFILE%");
                out = replace_ci(&out, &home.replace('\\', "/"), "%USERPROFILE%");
            }
        }
    }
    out = RULES.user_folder.replace_all(&out, "%USERPROFILE%").into_owned();
    if let Ok(user) = std::env::var("USERNAME") {
        if user.chars().count() >= 2 {
            for sep in ['\\', '/'] {
                out = replace_ci(&out, &format!("{sep}{user}{sep}"), &format!("{sep}%USERNAME%{sep}"));
            }
        }
    }
    out
}

/// Case-insensitive literal replacement.
fn replace_ci(s: &str, needle: &str, with: &str) -> String {
    match Regex::new(&format!("(?i){}", regex::escape(needle))) {
        Ok(re) => re.replace_all(s, regex::NoExpand(with)).into_owned(),
        Err(_) => s.to_string(),
    }
}

/// Replaces `needle` where it stands as a word: not inside a longer run of letters or digits.
fn replace_word(s: &str, needle: &str, with: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find(needle) {
        let before = rest[..i].chars().next_back();
        let after = rest[i + needle.len()..].chars().next();
        let boundary = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        if boundary(before) && boundary(after) {
            out.push_str(&rest[..i]);
            out.push_str(with);
        } else {
            out.push_str(&rest[..i + needle.len()]);
        }
        rest = &rest[i + needle.len()..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_folder_is_masked_in_any_spelling() {
        // the shape alone, whoever's folder it is
        assert_eq!(mask(r"could not read C:\Users\Someone\AppData\Roaming\x.save"), r"could not read %USERPROFILE%\AppData\Roaming\x.save");
        assert_eq!(mask("at c:/users/someone/source/a.rs:12"), "at %USERPROFILE%/source/a.rs:12");
        assert_eq!(mask(r"\\?\C:\Users\Someone\x"), r"\\?\%USERPROFILE%\x");
        assert_eq!(mask("/mnt/c/Users/Someone/x and /home/someone/.local"), "%USERPROFILE%/x and %USERPROFILE%/.local");
        // this PC's own folder, as Windows names it
        if let Ok(home) = std::env::var("USERPROFILE") {
            let m = mask(&format!("{home}\\AppData\\Roaming\\Dirt Town Sync\\worlds.json"));
            assert!(!m.contains(&home), "{m}");
            assert!(m.starts_with("%USERPROFILE%"), "{m}");
        }
    }

    #[test]
    fn steam_accounts_are_masked() {
        assert_eq!(mask(r"%USERPROFILE%\AppData\Roaming\Dirt Town\123456789\saves\flower_hill.save"), r"%USERPROFILE%\AppData\Roaming\Dirt Town\<account>\saves\flower_hill.save");
        assert_eq!(mask("compatdata/5275590/pfx/drive_c/users/steamuser/AppData/Roaming/Dirt Town/42424242/saves"), "compatdata/5275590/pfx/drive_c/users/steamuser/AppData/Roaming/Dirt Town/<account>/saves");
        assert_eq!(mask("steam id 76561198012345678 joined"), "steam id <account> joined");
        assert_eq!(mask("steam: lobby 109775243000000042 created"), "steam: lobby <id> created");
        note_account("987654321");
        assert_eq!(mask("account 987654321 found"), "account <account> found");
        // the game's app ID and ordinary numbers stay
        assert_eq!(mask("app 5275590 tick 18000 size 5242880"), "app 5275590 tick 18000 size 5242880");
    }

    #[test]
    fn app_ids_are_masked() {
        assert_eq!(mask("world 01JFQ3ZK7M2XGB4R8N6P5T0WYV placed"), "world <id> placed");
        assert_eq!(mask("crew 7K3M0QX2Z9V1B4C8N6P5R2T0WY, device 0123456789ABCDEFGHJKMNPQRS"), "crew <id>, device <id>");
        // a version path keeps its shape
        assert_eq!(mask("worlds/01JFQ3ZK7M2XGB4R8N6P5T0WYV/v/18000-0123456789ABCDEFGHJKMNPQRS-ab12cd34.json"), "worlds/<id>/v/18000-<id>-ab12cd34.json");
    }

    #[test]
    fn invite_links_and_keys_lose_their_secret() {
        assert_eq!(
            mask("join dirttown-sync://join/cf/dts-crew-ab12cd34.diggers-x7k2p.workers.dev#7K3M0QX2Z9V1B4C8N6P5R2T0WY now"),
            "join dirttown-sync://join/cf/<crew-host>#<secret> now"
        );
        assert_eq!(mask("https://example.org/join#cf.host.k7Qp2vXe9LmR4tZa"), "https://example.org/join#<secret>");
        assert_eq!(mask(r"dirttown-sync://join/folder?path=C%3A%5CUsers%5Csomeone%5Ccrew#abc"), "dirttown-sync://join/folder?path=<path>#<secret>");
        assert_eq!(mask("Authorization: Bearer x9Y8z7-W6v5U4_t3S2"), "Authorization: Bearer <secret>");
        // a Cloudflare token or account ID that slipped into an error text
        assert_eq!(mask("token AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-Ab refused"), "token <secret> refused");
        assert_eq!(mask("account 0123456789abcdef0123456789abcdef"), "account <secret>");
    }

    #[test]
    fn crew_hosts_are_masked() {
        assert_eq!(mask("GET https://dts-crew-ab12cd34.sunday-diggers-x7k2p.workers.dev/files?prefix="), "GET https://<crew-host>/files?prefix=");
        assert_eq!(mask("host DTS-CREW-AB12CD34.Anna.workers.dev:443"), "host <crew-host>:443");
    }

    #[test]
    fn names_the_app_has_seen_are_masked_as_words() {
        note_name("Annabel");
        note_name("Ben Stone");
        note_world("Sand pit with Annabel");
        assert_eq!(mask("Annabel is playing"), "<name> is playing");
        assert_eq!(mask("from Ben Stone's PC"), "from <name>'s PC");
        assert_eq!(mask("world Sand pit with Annabel renamed"), "world <world> renamed");
        // not inside other words
        assert_eq!(mask("Annabelle and Benz"), "Annabelle and Benz");
        // names that are stand-in words or a single letter are not taken
        note_name("id");
        note_name("A");
        assert_eq!(mask("an id A"), "an id A");
    }

    #[test]
    fn masking_twice_changes_nothing() {
        let line = r"placed C:\Users\Someone\AppData\Roaming\Dirt Town\123456789\saves\x.2.save for crew 7K3M0QX2Z9V1B4C8N6P5R2T0WY at dts-crew-ab12cd34.a.workers.dev";
        let once = mask(line);
        assert_eq!(mask(&once), once);
        assert_eq!(once, r"placed %USERPROFILE%\AppData\Roaming\Dirt Town\<account>\saves\x.2.save for crew <id> at <crew-host>");
    }

    #[test]
    fn log_rotates_at_a_megabyte_and_tail_reads_both_files() {
        let dir = tempfile::tempdir().unwrap();
        let line = format!("{}\n", "log line ".repeat(11));
        for _ in 0..(MAX_BYTES / 100) {
            append(dir.path(), &line);
        }
        assert!(!dir.path().join(PREV).exists(), "exactly full: not moved yet");
        append(dir.path(), "first of the new file\n");
        assert!(dir.path().join(PREV).exists());
        assert_eq!(std::fs::read_to_string(dir.path().join(FILE)).unwrap(), "first of the new file\n");
        let t = tail_in(dir.path(), 3);
        assert_eq!(t.len(), 3);
        assert_eq!(t[2], "first of the new file");
        assert_eq!(t[0], "log line ".repeat(11));
        // a third file never appears
        for _ in 0..(MAX_BYTES / 100) + 1 {
            append(dir.path(), &line);
        }
        let files = std::fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(files, 2);
    }

    #[test]
    fn tail_masks_lines_written_before_a_name_was_known() {
        let dir = tempfile::tempdir().unwrap();
        append(dir.path(), "2026-12-14T10:00:00Z INFO Zebulon joined\n");
        note_name("Zebulon");
        assert_eq!(tail_in(dir.path(), 10), vec!["2026-12-14T10:00:00Z INFO <name> joined".to_string()]);
    }
}
