//! The game's log (spec §4.5): line patterns and a tail that survives the game restarting.
//!
//! Patterns are checked against game 0.2.0's real log: lines carry no timestamp, several
//! lines continue after the part the spec names (`save: wrote <path> at tick N, 25 machine(s)…`,
//! `Dirt Town 0.2.0 (5c25db8fe242), data …`), and paths mix `\` and `/`.

use regex::Regex;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    Version { version: String, build: String },
    /// Slot file name (e.g. `flower_hill.3.save`).
    Loaded { slot: String, tick: u64 },
    Wrote { slot: String, tick: u64 },
    Hosting,
    Left,
    MainMenu,
    Quit,
    DataStamp(String),
    Lobby(String),
    PlayerJoined,
}

struct Patterns {
    version: Regex,
    loaded: Regex,
    wrote: Regex,
    stamp: Regex,
    lobby: Regex,
    prefix: Regex,
}

fn pats() -> &'static Patterns {
    static P: OnceLock<Patterns> = OnceLock::new();
    P.get_or_init(|| Patterns {
        version: Regex::new(r"^Dirt Town (\d+\.\d+\.\d+) \(([0-9a-f]+)\)").unwrap(),
        loaded: Regex::new(r"^save: loaded at tick (\d+)\b.* from (.+)$").unwrap(),
        wrote: Regex::new(r"^save: wrote (.+?) at tick (\d+)").unwrap(),
        stamp: Regex::new(r"^data stamp: ([0-9a-f]{16})\b").unwrap(),
        lobby: Regex::new(r"^steam: lobby (\d+) created").unwrap(),
        prefix: Regex::new(r"^\[[^\]]*\]\s*").unwrap(),
    })
}

/// The file name at the end of a path written with `\`, `/` or both.
pub fn file_name_of(path: &str) -> String {
    path.trim().rsplit(['/', '\\']).next().unwrap_or("").to_string()
}

pub fn parse_line(line: &str) -> Option<LogEvent> {
    let p = pats();
    let line = line.trim_end_matches(['\r', '\n']);
    let line = p.prefix.replace(line, "");
    let line = line.as_ref();
    if let Some(c) = p.loaded.captures(line) {
        return Some(LogEvent::Loaded { slot: file_name_of(&c[2]), tick: c[1].parse().ok()? });
    }
    if let Some(c) = p.wrote.captures(line) {
        return Some(LogEvent::Wrote { slot: file_name_of(&c[1]), tick: c[2].parse().ok()? });
    }
    if line.starts_with("net: hosting on Steam") {
        return Some(LogEvent::Hosting);
    }
    if line.starts_with("net: left the session") {
        return Some(LogEvent::Left);
    }
    if line.starts_with("net: player ") && line.contains(" joined") {
        return Some(LogEvent::PlayerJoined);
    }
    if line.starts_with("main menu") {
        return Some(LogEvent::MainMenu);
    }
    if line.starts_with("quit:") {
        return Some(LogEvent::Quit);
    }
    if let Some(c) = p.stamp.captures(line) {
        return Some(LogEvent::DataStamp(c[1].to_string()));
    }
    if let Some(c) = p.lobby.captures(line) {
        return Some(LogEvent::Lobby(c[1].to_string()));
    }
    if let Some(c) = p.version.captures(line) {
        return Some(LogEvent::Version { version: c[1].to_string(), build: c[2].to_string() });
    }
    None
}

/// What the log says about the current run.
#[derive(Debug, Clone, Default)]
pub struct Session {
    pub version: Option<String>,
    pub build: Option<String>,
    pub data_stamp: Option<String>,
    pub lobby: Option<String>,
    /// Slot open in the game now.
    pub open_slot: Option<String>,
    /// Slot named by the last `save: loaded` of this run (spec §4.3 (b)).
    pub last_loaded: Option<String>,
    pub in_main_menu: bool,
    /// `net: hosting on Steam` seen in the current session.
    pub hosting: bool,
}

impl Session {
    /// A new run starts: keep what is kept from the last run (version, stamp).
    pub fn new_run(&mut self) {
        *self = Session { version: self.version.clone(), build: self.build.clone(), data_stamp: self.data_stamp.clone(), ..Default::default() };
    }

    pub fn apply(&mut self, ev: &LogEvent) {
        match ev {
            LogEvent::Version { version, build } => {
                self.version = Some(version.clone());
                self.build = Some(build.clone());
            }
            LogEvent::Loaded { slot, .. } => {
                self.open_slot = Some(slot.clone());
                self.last_loaded = Some(slot.clone());
                self.in_main_menu = false;
            }
            // A game started with "Neu" logs no `save: loaded`; its first write names its slot.
            LogEvent::Wrote { slot, .. } if self.open_slot.is_none() => {
                self.open_slot = Some(slot.clone());
                self.last_loaded = Some(slot.clone());
                self.in_main_menu = false;
            }
            LogEvent::Wrote { .. } | LogEvent::PlayerJoined => {}
            LogEvent::Hosting => {
                self.hosting = true;
                self.in_main_menu = false;
            }
            LogEvent::Left => {
                self.open_slot = None;
                self.hosting = false;
            }
            LogEvent::MainMenu => {
                self.open_slot = None;
                self.hosting = false;
                self.in_main_menu = true;
            }
            LogEvent::Quit => {
                self.open_slot = None;
                self.hosting = false;
            }
            LogEvent::DataStamp(s) => self.data_stamp = Some(s.clone()),
            LogEvent::Lobby(l) => self.lobby = Some(l.clone()),
        }
    }
}

/// Tails `dirttown.log`. Rereads from the start when the file shrinks or its first bytes change
/// (the game replaced it on a new run).
pub struct LogTail {
    path: PathBuf,
    offset: u64,
    head: Vec<u8>,
    partial: Vec<u8>,
}

pub struct TailRead {
    /// The file was replaced (new run); `lines` start at its beginning.
    pub restarted: bool,
    pub lines: Vec<String>,
}

// The first lines are the same on every run; the run log name on line 3 differs.
const HEAD: usize = 512;

impl LogTail {
    pub fn new(path: PathBuf) -> Self {
        LogTail { path, offset: 0, head: Vec::new(), partial: Vec::new() }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn read(&mut self) -> TailRead {
        let mut out = TailRead { restarted: false, lines: Vec::new() };
        let Ok(mut f) = std::fs::File::open(&self.path) else { return out };
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        let mut head = vec![0u8; HEAD.min(len as usize)];
        if f.read_exact(&mut head).is_err() {
            return out;
        }
        let replaced = len < self.offset || (!self.head.is_empty() && !head.starts_with(&self.head) && !self.head.starts_with(&head));
        if replaced {
            out.restarted = self.offset > 0;
            self.offset = 0;
            self.partial.clear();
        }
        if head.len() > self.head.len() || replaced {
            self.head = head;
        }
        if len <= self.offset {
            return out;
        }
        if f.seek(SeekFrom::Start(self.offset)).is_err() {
            return out;
        }
        let mut buf = Vec::new();
        if f.take(len - self.offset).read_to_end(&mut buf).is_err() {
            return out;
        }
        self.offset += buf.len() as u64;
        self.partial.extend_from_slice(&buf);
        if let Some(last_nl) = self.partial.iter().rposition(|&b| b == b'\n') {
            let rest = self.partial.split_off(last_nl + 1);
            let done = std::mem::replace(&mut self.partial, rest);
            for line in done.split(|&b| b == b'\n') {
                if !line.is_empty() {
                    out.lines.push(String::from_utf8_lossy(line).trim_end_matches('\r').to_string());
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_line_shapes() {
        assert_eq!(
            parse_line(r"Dirt Town 0.2.0 (5c25db8fe242), data C:\Program Files (x86)\Steam\steamapps\common\Dirt Town/data"),
            Some(LogEvent::Version { version: "0.2.0".into(), build: "5c25db8fe242".into() })
        );
        assert_eq!(
            parse_line(r"save: loaded at tick 495, 14 of 14 record(s) on 14 machine(s), on foot, from C:\Users\X\AppData\Roaming\Dirt Town\1/saves/flower_hill.3.save"),
            Some(LogEvent::Loaded { slot: "flower_hill.3.save".into(), tick: 495 })
        );
        assert_eq!(
            parse_line(r"save: wrote C:\Users\X\AppData\Roaming\Dirt Town\1/saves/valley.save at tick 27860, 25 machine(s), 10.32 MB of which 10.27 MB is ground"),
            Some(LogEvent::Wrote { slot: "valley.save".into(), tick: 27860 })
        );
        assert_eq!(parse_line("net: hosting on Steam as 76561197960265729"), Some(LogEvent::Hosting));
        assert_eq!(parse_line("net: left the session, 0.00 s to send what was queued"), Some(LogEvent::Left));
        assert_eq!(parse_line("main menu"), Some(LogEvent::MainMenu));
        assert_eq!(parse_line("main menu: 2 site row(s) read in 32.3 ms"), Some(LogEvent::MainMenu));
        assert_eq!(parse_line("quit: main menu"), Some(LogEvent::Quit));
        assert_eq!(
            parse_line(r"data stamp: 84379b9ca23f615b over C:\Steam\Dirt Town/data in 5189 ms"),
            Some(LogEvent::DataStamp("84379b9ca23f615b".into()))
        );
        assert_eq!(parse_line("steam: lobby 109775243000000042 created"), Some(LogEvent::Lobby("109775243000000042".into())));
        assert_eq!(parse_line("steam: creating a lobby"), None);
        assert_eq!(parse_line("save: 0 machine(s) removed, 1 built, 23 machine(s) in 25 numbers"), None);
        assert_eq!(parse_line("[11:20:05] main menu"), Some(LogEvent::MainMenu));
    }

    #[test]
    fn a_new_game_from_the_main_menu_counts_as_open_from_its_first_save() {
        // game 0.2.0's log of "Neu": no `save: loaded`, the first line naming the slot is its save
        let mut s = Session::default();
        for line in [
            "main menu",
            "main menu: 2 site row(s) read in 32.2 ms",
            r"recipe: C:\Program Files (x86)\Steam\steamapps\common\Dirt Town/data/sites\flower_hill\flower_hill.toml lays a field as a [[feature]]; read as its [field] table",
            r"save: wrote C:\Users\X\AppData\Roaming\Dirt Town\1/saves/flower_hill.2.save at tick 451, 14 machine(s), 0.61 MB of which 0.59 MB is ground",
        ] {
            if let Some(ev) = parse_line(line) {
                s.apply(&ev);
            }
        }
        assert!(!s.in_main_menu);
        assert_eq!(s.open_slot.as_deref(), Some("flower_hill.2.save"));
        assert_eq!(s.last_loaded.as_deref(), Some("flower_hill.2.save"));
        // a loaded world's saves change nothing; leaving ends it as before
        s.apply(&LogEvent::Wrote { slot: "other.save".into(), tick: 9 });
        assert_eq!(s.open_slot.as_deref(), Some("flower_hill.2.save"));
        s.apply(&LogEvent::Left);
        s.apply(&LogEvent::MainMenu);
        assert!(s.in_main_menu && s.open_slot.is_none());
    }

    #[test]
    fn tail_follows_appends_and_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("dirttown.log");
        std::fs::write(&p, "Dirt Town 0.2.0 (abc), data x\nmain menu\npart").unwrap();
        let mut t = LogTail::new(p.clone());
        let r = t.read();
        assert_eq!(r.lines, vec!["Dirt Town 0.2.0 (abc), data x", "main menu"]);
        assert!(!r.restarted);
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        f.write_all(b"ial line\r\nquit: x\n").unwrap();
        drop(f);
        assert_eq!(t.read().lines, vec!["partial line", "quit: x"]);
        assert!(t.read().lines.is_empty());
        // New run: file replaced by a shorter one.
        std::fs::write(&p, "data: packed\nmain menu\n").unwrap();
        let r = t.read();
        assert!(r.restarted);
        assert_eq!(r.lines, vec!["data: packed", "main menu"]);
    }
}
