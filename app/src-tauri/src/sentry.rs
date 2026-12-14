//! Reports as Sentry envelopes, built here from exactly what the player saw and posted with reqwest. There is no
//! Sentry SDK: nothing captures on its own and nothing is added on the way (no machine name, no installation ID,
//! no breadcrumbs, sessions or tracing). Every event tells Sentry never to infer the sender's address
//! (`sdk.settings.infer_ip: "never"`) and carries an empty `user.ip_address`.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

/// The DSN compiled in by `build.rs` (`DTS_SENTRY_DSN` or the untracked `eng/sentry.dsn`); `None` in builds without one.
pub const BUILT_DSN: Option<&str> = option_env!("DTS_SENTRY_DSN_BUILT");

/// Where an envelope goes: the project's envelope address and its public key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub url: String,
    pub key: String,
    loopback: bool,
}

impl Endpoint {
    /// Only Sentry's own hosts over HTTPS (`https://<key>@<org>.ingest.<region>.sentry.io/<project>`), or this PC
    /// over HTTP for tests (`http://<key>@127.0.0.1:<port>/<project>`).
    pub fn parse(dsn: &str) -> Option<Endpoint> {
        let u = reqwest::Url::parse(dsn.trim()).ok()?;
        let host = u.host_str()?.to_ascii_lowercase();
        let sentry = u.scheme() == "https" && host.ends_with(".sentry.io") && host.len() > ".sentry.io".len();
        let loopback = u.scheme() == "http" && host == "127.0.0.1";
        let key = u.username();
        let segments: Vec<&str> = u.path().trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
        let project = *segments.last()?;
        if !(sentry || loopback) || key.is_empty() || !project.chars().all(|c| c.is_ascii_digit()) || u.query().is_some() {
            return None;
        }
        let prefix: String = segments[..segments.len() - 1].iter().map(|s| format!("/{s}")).collect();
        let port = u.port().map(|p| format!(":{p}")).unwrap_or_default();
        Some(Endpoint { url: format!("{}://{host}{port}{prefix}/api/{project}/envelope/", u.scheme()), key: key.to_string(), loopback })
    }

    /// The endpoint this build sends to, if it has one.
    pub fn built_in() -> Option<Endpoint> {
        BUILT_DSN.and_then(Endpoint::parse)
    }
}

/// What every report says about the app it comes from.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppInfo {
    pub version: String,
    /// `release` or `dev`.
    pub build: String,
    /// "Windows 11 24H2 (build 26100.4061)".
    pub os: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    Problem,
    Idea,
}

/// A problem or an idea, as the player sends it.
#[derive(Debug, Clone)]
pub struct Feedback {
    pub id: String,
    pub kind: ReportKind,
    pub text: String,
    pub contact: String,
    /// What the dialog showed under "Include diagnostics"; `None` when the player unticked it.
    pub diagnostics: Option<String>,
}

/// One frame of a crash, innermost last in [`CrashRecord::frames`] order as written (caller first).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Frame {
    pub function: String,
    pub file: Option<String>,
    pub line: Option<u32>,
    pub in_app: bool,
}

/// A crash or an error, as written on this PC (masked) and sent if the player allows it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CrashRecord {
    pub id: String,
    /// When it happened (UTC, RFC 3339).
    pub at: String,
    pub app: AppInfo,
    /// `panic` (Rust) or `ui` (the window's script).
    pub source: String,
    /// The app ended with it (a panic on the main thread); otherwise it carried on.
    pub fatal: bool,
    /// `panic`, or the script error's name.
    pub kind: String,
    pub message: String,
    /// Where it was raised, `file:line:column`.
    pub location: Option<String>,
    pub thread: Option<String>,
    /// Caller first, the frame that raised it last (Sentry's order).
    pub frames: Vec<Frame>,
    pub log: Vec<String>,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A fresh Sentry event ID: 32 hex digits.
pub fn event_id() -> String {
    hex(&dts_core::util::random_bytes::<16>())
}

fn now_rfc3339() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

/// The parts every event carries; nothing about the PC beyond the app's version and Windows'.
fn base_event(event_id: &str, app: &AppInfo, level: &str, tags: Value) -> Value {
    json!({
        "event_id": event_id,
        "timestamp": now_rfc3339(),
        "platform": "other",
        "level": level,
        "logger": "dirttown-sync",
        "release": format!("dirttown-sync@{}", app.version),
        "environment": if app.build == "dev" { "dev" } else { "release" },
        "tags": tags,
        "contexts": {
            "os": { "name": "Windows", "version": app.os },
            "app": { "app_version": app.version },
        },
        // a null address tells Sentry not to take one from the connection; infer_ip says the same
        "user": { "ip_address": Value::Null },
        "sdk": { "name": "dirttown-sync", "version": app.version, "settings": { "infer_ip": "never" } },
    })
}

/// One envelope: its header line, then each item's header and payload.
fn envelope(event_id: &str, items: &[(Value, Vec<u8>)]) -> Vec<u8> {
    let mut out = serde_json::to_vec(&json!({ "event_id": event_id, "sent_at": now_rfc3339() })).unwrap();
    out.push(b'\n');
    for (header, payload) in items {
        let mut h = header.clone();
        h["length"] = json!(payload.len());
        out.extend(serde_json::to_vec(&h).unwrap());
        out.push(b'\n');
        out.extend(payload);
        out.push(b'\n');
    }
    out
}

fn text_attachment(name: &str, text: &str) -> (Value, Vec<u8>) {
    (json!({ "type": "attachment", "filename": name, "content_type": "text/plain", "attachment_type": "event.attachment" }), text.as_bytes().to_vec())
}

/// A problem or an idea: Sentry user feedback, the diagnostics attached as `diagnostics.txt` when the player kept them.
pub fn feedback_envelope(app: &AppInfo, f: &Feedback) -> Vec<u8> {
    let id = event_id();
    let kind = match f.kind {
        ReportKind::Problem => "problem",
        ReportKind::Idea => "idea",
    };
    let tags = json!({ "kind": kind, "report": f.id, "build": app.build, "diagnostics": if f.diagnostics.is_some() { "yes" } else { "no" } });
    let mut event = base_event(&id, app, "info", tags);
    let contact = f.contact.trim();
    let mut feedback = json!({ "message": f.text.trim() });
    if !contact.is_empty() {
        if contact.contains('@') && !contact.contains(char::is_whitespace) {
            feedback["contact_email"] = json!(contact);
        } else {
            feedback["name"] = json!(contact);
        }
    }
    event["contexts"]["feedback"] = feedback;
    event["type"] = json!("feedback");
    let mut items = vec![(json!({ "type": "feedback", "content_type": "application/json" }), serde_json::to_vec(&event).unwrap())];
    if let Some(d) = &f.diagnostics {
        items.push(text_attachment("diagnostics.txt", d));
    }
    envelope(&id, &items)
}

/// A crash or an error: an event with the exception and its frames, the log lines attached as `log.txt`.
pub fn crash_envelope(r: &CrashRecord) -> Vec<u8> {
    let id = event_id();
    let tags = json!({ "kind": "crash", "report": r.id, "build": r.app.build, "source": r.source });
    let mut event = base_event(&id, &r.app, if r.fatal { "fatal" } else { "error" }, tags);
    let mut frames: Vec<Value> = r
        .frames
        .iter()
        .map(|f| {
            let mut v = json!({ "function": f.function, "in_app": f.in_app });
            if let Some(file) = &f.file {
                v["filename"] = json!(file);
            }
            if let Some(line) = f.line {
                v["lineno"] = json!(line);
            }
            v
        })
        .collect();
    if frames.is_empty() {
        // Sentry needs a frame to show a stack; the place it was raised stands in.
        let (file, line) = split_location(r.location.as_deref());
        let mut v = json!({ "function": r.kind, "in_app": true });
        if let Some(file) = file {
            v["filename"] = json!(file);
        }
        if let Some(line) = line {
            v["lineno"] = json!(line);
        }
        frames.push(v);
    }
    event["exception"] = json!({ "values": [{
        "type": r.kind,
        "value": r.message,
        "thread_id": r.thread,
        "mechanism": { "type": if r.source == "ui" { "onerror" } else { "panic" }, "handled": !r.fatal },
        "stacktrace": { "frames": frames },
    }]});
    event["extra"] = json!({ "happened": r.at, "location": r.location });
    let mut items = vec![(json!({ "type": "event", "content_type": "application/json" }), serde_json::to_vec(&event).unwrap())];
    if !r.log.is_empty() {
        items.push(text_attachment("log.txt", &r.log.join("\n")));
    }
    envelope(&id, &items)
}

/// `src\x.rs:12:5` → (`src\x.rs`, 12).
pub fn split_location(loc: Option<&str>) -> (Option<String>, Option<u32>) {
    let Some(loc) = loc else { return (None, None) };
    let mut parts = loc.rsplitn(3, ':');
    let (col, line, file) = (parts.next(), parts.next(), parts.next());
    match (file, line.and_then(|l| l.parse().ok()), col.and_then(|c| c.parse::<u32>().ok())) {
        (Some(f), Some(l), Some(_)) => (Some(f.to_string()), Some(l)),
        _ => (Some(loc.to_string()), None),
    }
}

/// Why a report didn't go. The window says it in the player's words.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SendError {
    /// This build has no place to send reports to.
    NotSetUp,
    NoConnection,
    NoAnswer,
    /// The service is busy or down for a moment (429, 5xx).
    Busy { status: u16 },
    /// The service refused it (4xx); sending it again won't help.
    Refused { status: u16 },
}

impl std::fmt::Display for SendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SendError::NotSetUp => write!(f, "reporting isn't set up in this build"),
            SendError::NoConnection => write!(f, "no connection to the report service"),
            SendError::NoAnswer => write!(f, "the report service didn't answer in time"),
            SendError::Busy { status } => write!(f, "the report service answered {status} (busy)"),
            SendError::Refused { status } => write!(f, "the report service refused the report ({status})"),
        }
    }
}

/// Posts one envelope.
pub async fn send(ep: &Endpoint, version: &str, body: Vec<u8>) -> Result<(), SendError> {
    let mut client = reqwest::Client::builder().timeout(Duration::from_secs(30)).user_agent(format!("dirttown-sync/{version}"));
    if ep.loopback {
        client = client.no_proxy();
    }
    let client = client.build().map_err(|_| SendError::NoConnection)?;
    let auth = format!("Sentry sentry_version=7, sentry_client=dirttown-sync/{version}, sentry_key={}", ep.key);
    let r = client
        .post(&ep.url)
        .header("Content-Type", "application/x-sentry-envelope")
        .header("X-Sentry-Auth", auth)
        .body(body)
        .send()
        .await
        .map_err(|e| if e.is_timeout() { SendError::NoAnswer } else { SendError::NoConnection })?;
    let status = r.status().as_u16();
    match status {
        200..=299 => Ok(()),
        408 | 429 | 500..=599 => Err(SendError::Busy { status }),
        _ => Err(SendError::Refused { status }),
    }
}

// ---------------------------------------------------------------------------------------------- tests

#[cfg(test)]
pub mod tests {
    use super::*;

    /// Splits an envelope into its header and items (header, payload).
    pub fn parse_envelope(b: &[u8]) -> (Value, Vec<(Value, Vec<u8>)>) {
        let nl = b.iter().position(|&c| c == b'\n').unwrap();
        let head: Value = serde_json::from_slice(&b[..nl]).unwrap();
        let mut at = nl + 1;
        let mut items = Vec::new();
        while at < b.len() {
            let end = at + b[at..].iter().position(|&c| c == b'\n').unwrap();
            let h: Value = serde_json::from_slice(&b[at..end]).unwrap();
            let len = h["length"].as_u64().unwrap() as usize;
            let payload = b[end + 1..end + 1 + len].to_vec();
            assert_eq!(b[end + 1 + len], b'\n', "an item ends with a newline");
            at = end + 2 + len;
            items.push((h, payload));
        }
        (head, items)
    }

    fn app() -> AppInfo {
        AppInfo { version: "0.1.7".into(), build: "release".into(), os: "Windows 11 24H2 (build 26100.4061)".into() }
    }

    /// A made-up DSN from its parts, so that no file in the repository holds a DSN-shaped text (the scans look for one).
    fn dsn(scheme: &str, key: &str, rest: &str) -> String {
        let at = if key.is_empty() { String::new() } else { format!("{key}@") };
        format!("{scheme}://{at}{rest}")
    }

    #[test]
    fn only_sentry_over_https_or_this_pc_over_http() {
        let ep = Endpoint::parse(&dsn("https", "abc123", "o4507.ingest.de.sentry.io/4508123")).unwrap();
        assert_eq!(ep.url, "https://o4507.ingest.de.sentry.io/api/4508123/envelope/");
        assert_eq!(ep.key, "abc123");
        assert!(!ep.loopback);
        let ep = Endpoint::parse(&dsn("http", "k", "127.0.0.1:41234/7")).unwrap();
        assert_eq!(ep.url, "http://127.0.0.1:41234/api/7/envelope/");
        assert!(ep.loopback);
        for bad in [
            dsn("http", "abc", "o1.ingest.de.sentry.io/1"),   // not https
            dsn("https", "abc", "sentry.io.example.com/1"),   // not Sentry's host
            dsn("https", "abc", "evil-sentry.io/1"),          // not a subdomain of sentry.io
            dsn("https", "", "o1.ingest.de.sentry.io/1"),     // no key
            dsn("https", "abc", "o1.ingest.de.sentry.io/"),   // no project
            dsn("https", "abc", "o1.ingest.de.sentry.io/x1"), // project not a number
            dsn("http", "abc", "localhost:9/1"),              // only 127.0.0.1 over http
            dsn("http", "abc", "192.168.1.2:9/1"),
            String::new(),
            "not a url".to_string(),
        ] {
            assert_eq!(Endpoint::parse(&bad), None, "{bad}");
        }
    }

    #[test]
    fn feedback_envelope_holds_what_the_player_saw_and_nothing_else() {
        let f = Feedback {
            id: "k7q2m9xa".into(),
            kind: ReportKind::Problem,
            text: "  The world didn't arrive.  ".into(),
            contact: "anna@example.org".into(),
            diagnostics: Some("Dirt Town Sync 0.1.7\nlog line".into()),
        };
        let (head, items) = parse_envelope(&feedback_envelope(&app(), &f));
        assert_eq!(head["event_id"].as_str().unwrap().len(), 32);
        assert!(head.get("dsn").is_none());
        assert_eq!(items.len(), 2);
        let (h, p) = &items[0];
        assert_eq!(h["type"], "feedback");
        assert_eq!(h["length"].as_u64().unwrap() as usize, p.len());
        let e: Value = serde_json::from_slice(p).unwrap();
        assert_eq!(e["type"], "feedback");
        assert_eq!(e["event_id"], head["event_id"]);
        assert_eq!(e["release"], "dirttown-sync@0.1.7");
        assert_eq!(e["sdk"]["settings"]["infer_ip"], "never");
        assert!(e["user"].as_object().unwrap().contains_key("ip_address"));
        assert_eq!(e["user"]["ip_address"], Value::Null);
        assert_eq!(e["user"].as_object().unwrap().len(), 1, "nothing else about the user");
        assert_eq!(e["contexts"]["feedback"]["message"], "The world didn't arrive.");
        assert_eq!(e["contexts"]["feedback"]["contact_email"], "anna@example.org");
        assert_eq!(e["tags"]["kind"], "problem");
        assert_eq!(e["tags"]["report"], "k7q2m9xa");
        assert_eq!(e["tags"]["build"], "release");
        for absent in ["server_name", "breadcrumbs", "modules", "request", "dist"] {
            assert!(e.get(absent).is_none(), "{absent}");
        }
        let (h, p) = &items[1];
        assert_eq!(h["type"], "attachment");
        assert_eq!(h["filename"], "diagnostics.txt");
        assert_eq!(h["content_type"], "text/plain");
        assert_eq!(p, b"Dirt Town Sync 0.1.7\nlog line");
    }

    #[test]
    fn feedback_without_diagnostics_or_with_a_name() {
        let f = Feedback { id: "a".into(), kind: ReportKind::Idea, text: "More hills".into(), contact: "Anna on Discord".into(), diagnostics: None };
        let (_, items) = parse_envelope(&feedback_envelope(&app(), &f));
        assert_eq!(items.len(), 1);
        let e: Value = serde_json::from_slice(&items[0].1).unwrap();
        assert_eq!(e["contexts"]["feedback"]["name"], "Anna on Discord");
        assert!(e["contexts"]["feedback"].get("contact_email").is_none());
        assert_eq!(e["tags"]["kind"], "idea");
        assert_eq!(e["tags"]["diagnostics"], "no");
        let f = Feedback { contact: "  ".into(), ..f };
        let e: Value = serde_json::from_slice(&parse_envelope(&feedback_envelope(&app(), &f)).1[0].1).unwrap();
        assert_eq!(e["contexts"]["feedback"].as_object().unwrap().len(), 1);
    }

    pub fn record() -> CrashRecord {
        CrashRecord {
            id: "p4n1c0ab".into(),
            at: "2026-12-14T18:05:00Z".into(),
            app: app(),
            source: "panic".into(),
            fatal: true,
            kind: "panic".into(),
            message: "index out of bounds".into(),
            location: Some(r"crates\core\src\engine.rs:1234:5".into()),
            thread: Some("main".into()),
            frames: vec![
                Frame { function: "dirttown_sync::shell::run".into(), file: Some(r"app\src-tauri\src\shell.rs".into()), line: Some(10), in_app: true },
                Frame { function: "dts_core::engine::Engine::step".into(), file: None, line: None, in_app: true },
            ],
            log: vec!["2026-12-14T18:04:59Z INFO game started".into()],
        }
    }

    #[test]
    fn crash_envelope_has_the_exception_frames_and_log() {
        let (head, items) = parse_envelope(&crash_envelope(&record()));
        assert_eq!(items.len(), 2);
        let (h, p) = &items[0];
        assert_eq!(h["type"], "event");
        let e: Value = serde_json::from_slice(p).unwrap();
        assert_eq!(e["event_id"], head["event_id"]);
        assert_eq!(e["level"], "fatal");
        assert_eq!(e["release"], "dirttown-sync@0.1.7");
        assert_eq!(e["sdk"]["settings"]["infer_ip"], "never");
        assert_eq!(e["user"]["ip_address"], Value::Null);
        assert_eq!(e["tags"]["kind"], "crash");
        assert_eq!(e["tags"]["report"], "p4n1c0ab");
        let x = &e["exception"]["values"][0];
        assert_eq!(x["type"], "panic");
        assert_eq!(x["value"], "index out of bounds");
        assert_eq!(x["mechanism"]["handled"], false);
        let frames = x["stacktrace"]["frames"].as_array().unwrap();
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0]["function"], "dirttown_sync::shell::run");
        assert_eq!(frames[0]["lineno"], 10);
        assert!(frames[1].get("filename").is_none());
        assert_eq!(e["extra"]["happened"], "2026-12-14T18:05:00Z");
        assert!(e.get("server_name").is_none());
        let (h, p) = &items[1];
        assert_eq!(h["filename"], "log.txt");
        assert_eq!(p, b"2026-12-14T18:04:59Z INFO game started");
    }

    #[test]
    fn a_crash_without_frames_shows_where_it_was_raised() {
        let r = CrashRecord { frames: vec![], log: vec![], fatal: false, ..record() };
        let (_, items) = parse_envelope(&crash_envelope(&r));
        assert_eq!(items.len(), 1, "no log, no attachment");
        let e: Value = serde_json::from_slice(&items[0].1).unwrap();
        assert_eq!(e["level"], "error");
        let f = &e["exception"]["values"][0]["stacktrace"]["frames"][0];
        assert_eq!(f["filename"], r"crates\core\src\engine.rs");
        assert_eq!(f["lineno"], 1234);
        assert_eq!(split_location(Some("a.rs:x")), (Some("a.rs:x".into()), None));
    }
}
