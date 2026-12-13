//! The feed (`updates/latest.json`, Tauri's static format) against the updater plugin's own parser, over a local
//! server and without internet. Also the check of a release the script built (ignored tests, run by `eng/release.sh`).

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;

use tauri::test::{mock_builder, mock_context, noop_assets};
use tauri_plugin_updater::UpdaterExt;

/// Serves `body` with `status` to every request, on a free local port. Returns the feed URL.
fn serve(status: &str, body: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let status = status.to_string();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut c) = conn else { continue };
            let mut buf = [0u8; 4096];
            let _ = c.read(&mut buf);
            let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = c.write_all(head.as_bytes());
            let _ = c.write_all(&body);
        }
    });
    format!("http://127.0.0.1:{port}/latest.json")
}

/// An app that carries the updater plugin, as the real one does, running `version` and asking `feed`.
fn app(version: &str, feed: &str) -> tauri::App<tauri::test::MockRuntime> {
    let mut ctx = mock_context(noop_assets());
    ctx.package_info_mut().version = version.parse().unwrap();
    ctx.config_mut().plugins.0.insert(
        "updater".into(),
        serde_json::json!({ "pubkey": "not checked here", "endpoints": [feed], "dangerousInsecureTransportProtocol": true }),
    );
    mock_builder().plugin(tauri_plugin_updater::Builder::new().build()).build(ctx).unwrap()
}

fn fixture() -> Vec<u8> {
    std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/latest.json")).unwrap()
}

async fn check(app: &tauri::App<tauri::test::MockRuntime>) -> tauri_plugin_updater::Result<Option<tauri_plugin_updater::Update>> {
    app.handle().updater_builder().target("windows-x86_64").build().unwrap().check().await
}

#[tokio::test]
async fn newer_version_in_the_feed_is_found() {
    let app = app("0.1.0", &serve("200 OK", fixture()));
    let u = check(&app).await.unwrap().expect("0.2.0 is newer than 0.1.0");
    assert_eq!(u.version, "0.2.0");
    assert_eq!(u.download_url.as_str(), "https://github.com/glia-org/dirttownsync/releases/download/v0.2.0/DirtTownSync_0.2.0_x64-setup.exe");
    assert!(!u.signature.is_empty());
    assert_eq!(u.body.as_deref(), Some("Updates install themselves now."));
    assert_eq!(u.raw_json["version"], "0.2.0", "the entry that is kept for the next start");
}

#[tokio::test]
async fn same_or_older_version_is_not_an_update() {
    for running in ["0.2.0", "0.3.0"] {
        let app = app(running, &serve("200 OK", fixture()));
        assert!(check(&app).await.unwrap().is_none(), "running {running}");
    }
}

#[tokio::test]
async fn a_broken_or_missing_feed_is_an_error_the_app_ignores() {
    assert!(check(&app("0.1.0", &serve("404 Not Found", b"404: Not Found".to_vec()))).await.is_err());
    assert!(check(&app("0.1.0", &serve("200 OK", b"{ not json".to_vec()))).await.is_err());
    assert!(check(&app("0.1.0", &serve("200 OK", br#"{"version":"0.2.0","platforms":{}}"#.to_vec()))).await.is_err(), "no Windows entry");
}

/// `eng/release.sh` runs this on the `latest.json` it wrote: `DTS_FEED_FILE`, `DTS_FEED_VERSION`, `DTS_FEED_URL`.
#[tokio::test]
#[ignore]
async fn release_feed_is_read_by_the_updater() {
    let file = std::env::var("DTS_FEED_FILE").expect("DTS_FEED_FILE");
    let version = std::env::var("DTS_FEED_VERSION").expect("DTS_FEED_VERSION");
    let url = std::env::var("DTS_FEED_URL").expect("DTS_FEED_URL");
    let app = app("0.0.1", &serve("200 OK", std::fs::read(file).unwrap()));
    let u = check(&app).await.unwrap().expect("newer than 0.0.1");
    assert_eq!(u.version, version);
    assert_eq!(u.download_url.as_str(), url);
}

/// `eng/release.sh` runs this on the installer it built: the signature must verify with the public key the app
/// carries (`DTS_VERIFY_PUBKEY` overrides the one in `tauri.conf.json`, for a dry run with a throwaway key).
#[test]
#[ignore]
fn release_installer_verifies_with_the_apps_key() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let pubkey = std::env::var("DTS_VERIFY_PUBKEY").unwrap_or_else(|_| {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        conf["plugins"]["updater"]["pubkey"].as_str().unwrap().to_string()
    });
    let installer = std::fs::read(std::env::var("DTS_VERIFY_FILE").expect("DTS_VERIFY_FILE")).unwrap();
    let sig = std::fs::read_to_string(std::env::var("DTS_VERIFY_SIG").expect("DTS_VERIFY_SIG")).unwrap();
    let text = |b64: &str| String::from_utf8(STANDARD.decode(b64.trim()).expect("base64")).expect("utf-8");
    let key = minisign_verify::PublicKey::decode(&text(&pubkey)).expect("public key");
    let signature = minisign_verify::Signature::decode(&text(&sig)).expect("signature");
    key.verify(&installer, &signature, true).expect("the installer's signature does not match the app's public key");
    println!("trusted comment: {}", signature.trusted_comment());
}
