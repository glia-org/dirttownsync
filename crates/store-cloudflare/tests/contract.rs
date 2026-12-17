//! Store contract tests (spec §5.1) and manager actions against a crew Worker running locally.
//!
//! Skipped unless `DTS_CF_TEST_HOST` is set. Start a fresh Worker first (fresh state: setup
//! works once per Worker), from `worker/`:
//!
//! ```text
//! npx wrangler dev --port 8787 --var SETUP_SECRET:dev-setup-secret --persist-to <new empty folder>
//! ```
//!
//! then run with `DTS_CF_TEST_HOST=127.0.0.1:8787 DTS_CF_TEST_SETUP_SECRET=dev-setup-secret`.

use dts_api::{Connector, CrewStore, StoreError};
use dts_store_cloudflare::{parse_link, CloudflareConnector};
use std::sync::Arc;

const A: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAA";
const B: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBB";
const C: &str = "CCCCCCCCCCCCCCCCCCCCCCCCCC";

fn save(size: usize) -> Vec<u8> {
    let mut v: Vec<u8> = (0..size).map(|i| (i * 7 % 251) as u8).collect();
    v[..8].copy_from_slice(b"DIGSAVEG");
    v
}

#[tokio::test]
async fn contract_against_local_worker() {
    let Ok(host) = std::env::var("DTS_CF_TEST_HOST") else {
        eprintln!("DTS_CF_TEST_HOST not set: skipped");
        return;
    };
    let secret = std::env::var("DTS_CF_TEST_SETUP_SECRET").unwrap_or_else(|_| "dev-setup-secret".into());
    let conn = CloudflareConnector::new();

    // setup and join
    let (created, link) = conn.finish_setup(&host, &secret, "Diggers", A, "Anna").await.expect("setup");
    let a = created.store.clone();
    assert!(conn.handles(&link));
    assert_eq!(a.invite_link().await.unwrap().as_deref(), Some(link.as_str()));
    let crew_json = a.read("crew.json").await.unwrap();
    assert!(String::from_utf8(crew_json).unwrap().contains("\"Diggers\""));

    let p = conn.preview(&link).await.unwrap();
    assert_eq!((p.crew_name.as_str(), p.members.clone(), p.worlds), ("Diggers", vec!["Anna".to_string()], 0));
    let joined = conn.join(&link, B, "Ben").await.unwrap();
    assert_eq!(joined.address.crew, created.address.crew);
    assert_eq!(joined.address.name, "Diggers");
    let b = joined.store.clone();
    assert_eq!(b.invite_link().await.unwrap(), None, "only managers see the link");
    let c = conn.join(&link, C, "Chris").await.unwrap().store;

    // write_new twice → AlreadyExists
    let v = "worlds/W1/v/0000000001-AAAA-aaaaaaaa.json";
    a.write_new(v, b"{\"n\":1}").await.unwrap();
    assert_eq!(b.write_new(v, b"{\"n\":2}").await, Err(StoreError::AlreadyExists));
    assert_eq!(b.read(v).await.unwrap(), b"{\"n\":1}");

    // write_own replaces; only own paths
    let own = format!("members/{B}.json");
    b.write_own(&own, b"{\"v\":1}").await.unwrap();
    b.write_own(&own, b"{\"v\":2}").await.unwrap();
    assert_eq!(a.read(&own).await.unwrap(), b"{\"v\":2}");
    assert_eq!(a.write_own(&own, b"{}").await, Err(StoreError::Unauthorized));
    assert_eq!(a.write_own("worlds/W1/world.json", b"{}").await, Err(StoreError::Unauthorized));

    // list by prefix returns exactly the paths under it
    a.write_new("worlds/W1/world.json", b"{}").await.unwrap();
    a.write_new("worlds/W10/world.json", b"{}").await.unwrap();
    let mut paths: Vec<String> = b.list("worlds/W1/").await.unwrap().into_iter().map(|e| e.path).collect();
    paths.sort();
    assert_eq!(paths, [v, "worlds/W1/world.json"]);
    let e = b.list(&own).await.unwrap();
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].size, 7);
    assert!(e[0].written_at.ends_with('Z'));

    // read of a missing path → NotFound; delete twice succeeds
    assert_eq!(a.read("worlds/W9/world.json").await, Err(StoreError::NotFound));
    b.delete(v).await.unwrap();
    b.delete(v).await.unwrap();
    assert_eq!(a.read(v).await, Err(StoreError::NotFound));

    // 20 MB file round-trips
    let big = save(20 * 1024 * 1024);
    let blob = format!("worlds/W1/blobs/{}.save", "ab".repeat(32));
    a.write_new(&blob, &big).await.unwrap();
    assert!(c.read(&blob).await.unwrap() == big);
    // 60 MB goes up and down in parts (Worker version 3)
    let huge = save(60 * 1024 * 1024 + 17);
    let huge_path = format!("worlds/W1/blobs/{}.save", "68".repeat(32));
    a.write_new(&huge_path, &huge).await.unwrap();
    assert!(c.read(&huge_path).await.unwrap() == huge);
    assert_eq!(b.list(&huge_path).await.unwrap()[0].size, huge.len() as u64);
    assert_eq!(b.write_new(&huge_path, &save(5 * 1024 * 1024)).await, Err(StoreError::AlreadyExists));
    assert_eq!(a.file_limit().await.unwrap(), dts_api::FileLimit { max: 200 * 1024 * 1024, needs_update: false });
    assert_eq!(a.write_new(&format!("worlds/W1/blobs/{}.save", "cd".repeat(32)), &save(200 * 1024 * 1024 + 1)).await, Err(StoreError::TooLarge));
    let mut not_a_save = save(9 * 1024 * 1024);
    not_a_save[..8].copy_from_slice(b"NOTASAVE");
    assert_eq!(a.write_new(&format!("worlds/W1/blobs/{}.save", "12".repeat(32)), &not_a_save).await, Err(StoreError::Rejected));

    // concurrent uploads in parts of one path from two clients → exactly one succeeds
    for i in 0..3 {
        let path = format!("worlds/W2/blobs/{}.save", format!("{i}a").repeat(32));
        let (da, mut db) = (save(9 * 1024 * 1024), save(9 * 1024 * 1024));
        db[100] = 0xff;
        let (ra, rb) = tokio::join!(a.write_new(&path, &da), b.write_new(&path, &db));
        assert!(ra.is_ok() ^ rb.is_ok(), "round {i}: {ra:?} {rb:?}");
        assert_eq!(if ra.is_ok() { rb } else { ra }, Err(StoreError::AlreadyExists));
        let stored = c.read(&path).await.unwrap();
        assert!(stored == da || stored == db);
    }
    assert_eq!(a.write_new(&format!("worlds/W1/blobs/{}.save", "ef".repeat(32)), b"not a save").await, Err(StoreError::Rejected));
    assert_eq!(a.write_new("other/x.json", b"{}").await, Err(StoreError::Rejected));

    // storage use: managers only; deleting a file in parts frees its bytes
    let u = a.usage().await.unwrap().expect("usage for a manager");
    assert_eq!(u.limit_bytes, dts_store_cloudflare::STORAGE_LIMIT);
    assert_eq!(u.worlds[0], ("W1".to_string(), (big.len() + huge.len() + 2) as u64), "{u:?}");
    assert_eq!(u.worlds[1], ("W2".to_string(), 3 * 9 * 1024 * 1024), "{u:?}");
    assert!(u.used_bytes >= (big.len() + huge.len() + 3 * 9 * 1024 * 1024) as u64);
    assert_eq!(c.usage().await, Ok(None), "members see no storage use");
    a.delete(&huge_path).await.unwrap();
    let after = a.usage().await.unwrap().unwrap();
    assert_eq!(after.used_bytes, u.used_bytes - huge.len() as u64);
    assert_eq!(c.read(&huge_path).await, Err(StoreError::NotFound));

    // concurrent write_new from two clients → exactly one succeeds
    for i in 0..5 {
        let path = format!("worlds/W2/v/000000000{i}-race-00000000.json");
        let (ra, rb) = tokio::join!(a.write_new(&path, b"{\"by\":\"A\"}"), b.write_new(&path, b"{\"by\":\"B\"}"));
        assert!(ra.is_ok() ^ rb.is_ok(), "round {i}: {ra:?} {rb:?}");
        let loser = if ra.is_ok() { rb } else { ra };
        assert_eq!(loser, Err(StoreError::AlreadyExists));
    }

    // now
    let now = a.now().await.unwrap();
    assert!(now.len() == 20 && now.ends_with('Z'), "{now}");

    // managers
    assert_eq!(a.managers().await.unwrap(), [A]);
    assert_eq!(a.step_down().await, Err(StoreError::Rejected), "last manager");
    assert_eq!(b.make_manager(C).await, Err(StoreError::Unauthorized));
    a.make_manager(B).await.unwrap();
    let mut m = a.managers().await.unwrap();
    m.sort();
    assert_eq!(m, [A, B]);
    a.step_down().await.unwrap();
    assert_eq!(b.managers().await.unwrap(), [B]);
    assert_eq!(b.step_down().await, Err(StoreError::Rejected));
    b.make_manager(A).await.unwrap();

    // renew: old link refused with LinkRenewed, keys keep working
    let new_link = a.renew_invite().await.unwrap();
    assert_ne!(new_link, link);
    assert_eq!(parse_link(&new_link).unwrap().0, parse_link(&link).unwrap().0);
    assert!(matches!(conn.preview(&link).await, Err(dts_api::ActionError::Store(StoreError::LinkRenewed))));
    assert!(matches!(conn.join(&link, "DDDDDDDDDDDDDDDDDDDDDDDDDD", "Dora").await, Err(dts_api::ActionError::Store(StoreError::LinkRenewed))));
    assert_eq!(conn.preview(&new_link).await.unwrap().members.len(), 3);
    b.now().await.unwrap();
    c.now().await.unwrap();
    assert_eq!(a.invite_link().await.unwrap().as_deref(), Some(new_link.as_str()));

    // remove: the member's key stops working
    a.remove_member(C).await.unwrap();
    assert_eq!(c.list("").await, Err(StoreError::Removed));
    assert_eq!(c.write_own(&format!("batons/{C}.json"), b"{}").await, Err(StoreError::Removed));
    // ... and their link too: the remover holds a new one
    assert!(matches!(conn.join(&new_link, C, "Chris").await, Err(dts_api::ActionError::Store(StoreError::LinkRenewed))));
    let after = a.invite_link().await.unwrap().unwrap();
    assert_ne!(after, new_link);

    // a device in the crew joins again only with its own key, and keeps it
    assert!(matches!(conn.join(&after, B, "Mallory").await, Err(dts_api::ActionError::Store(StoreError::Rejected))));
    let re = conn.rejoin(&after, B, "Ben", &joined.secret).await.unwrap();
    assert_eq!(re.secret, joined.secret);

    // reconnect with the stored address and key
    let again: Arc<dyn CrewStore> = conn.reconnect(&joined.address, &joined.secret, B).await.unwrap();
    assert_eq!(again.read(&own).await.unwrap(), b"{\"v\":2}");

    // leave
    b.remove_member(B).await.unwrap();
    assert_eq!(again.now().await, Err(StoreError::Removed));
}
