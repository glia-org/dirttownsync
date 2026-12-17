//! A connected crew: the Worker's HTTP API (spec §5.3) as `Store` + `CrewStore`.

use crate::http::{enc, hex, Http, HttpRequest, HttpResponse};
use crate::link;
use async_trait::async_trait;
use dts_api::{CrewStore, Entry, FileLimit, Store, StoreError, StoreUsage};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The Worker's limits (worker.js): 200 MB per file, sent in parts (Worker version 3 and later),
/// 64 KB per JSON file.
pub const MAX_FILE: usize = 200 * 1024 * 1024;
/// What one request carries (`PUT`/`GET /v1/file`), and all a Worker before version 3 takes.
pub const MAX_SINGLE: usize = 20 * 1024 * 1024;
pub const MAX_JSON: usize = 64 * 1024;
/// Files above one part go in parts; the Worker names the size it uses at the start of an upload.
pub const PART: usize = 4 * 1024 * 1024;
/// What one crew may store: the Durable Object storage per object of Cloudflare's free plan.
/// Cloudflare's pages give 1 GB in one place and 10 GB in another; the app plans with 1 GB.
pub const STORAGE_LIMIT: u64 = 1_000_000_000;
/// The first Worker version that takes uploads and downloads in parts.
const PARTS_VERSION: u64 = 3;
/// Each part is tried this often before the transfer fails.
const TRIES: u32 = 4;
/// A Worker without parts is asked again after this long (its creator's app may have updated it).
const RECHECK: Duration = Duration::from_secs(60);

pub struct CloudflareStore {
    http: Arc<dyn Http>,
    host: String,
    base: String,
    key: String,
    device: String,
    /// Whether the Worker takes parts, and when that was learnt.
    parts: Mutex<Option<(bool, Instant)>>,
    /// The wait before the second try of a part; longer for each further try.
    pause: Duration,
}

impl CloudflareStore {
    pub(crate) fn new(http: Arc<dyn Http>, host: &str, key: &str, device: &str) -> Self {
        Self {
            http,
            host: host.to_string(),
            base: link::base_url(host),
            key: key.to_string(),
            device: device.to_string(),
            parts: Mutex::new(None),
            pause: Duration::from_secs(1),
        }
    }

    /// The Worker's host, e.g. `dts-crew-ab12cd34.sunday-diggers-x7k2p.workers.dev`.
    pub fn host(&self) -> &str {
        &self.host
    }

    fn req(&self, method: &'static str, path: &str) -> HttpRequest {
        HttpRequest::new(method, format!("{}{}", self.base, path)).header("Authorization", format!("Bearer {}", self.key))
    }

    async fn call(&self, req: HttpRequest) -> Result<HttpResponse, StoreError> {
        let res = self.http.send(req).await.map_err(|_| StoreError::Network)?;
        if (200..300).contains(&res.status) {
            Ok(res)
        } else {
            Err(store_error(&res))
        }
    }

    /// Sends a request that may be repeated: again after a network failure or a passing server
    /// error, up to [`TRIES`] times.
    async fn call_again(&self, req: HttpRequest) -> Result<HttpResponse, StoreError> {
        let mut last = StoreError::Network;
        for i in 0..TRIES {
            if i > 0 {
                tokio::time::sleep(self.pause * i).await;
            }
            match self.http.send(req.clone()).await {
                Err(_) => last = StoreError::Network,
                Ok(res) if (200..300).contains(&res.status) => return Ok(res),
                Ok(res) if matches!(res.status, 500 | 502 | 503 | 504) => last = store_error(&res),
                Ok(res) => return Err(store_error(&res)),
            }
        }
        Err(last)
    }

    /// Whether the Worker takes uploads and downloads in parts (version 3 and later), from its
    /// `/v1/health`.
    async fn takes_parts(&self) -> Result<bool, StoreError> {
        if let Some((parts, at)) = *self.parts.lock().unwrap() {
            if parts || at.elapsed() < RECHECK {
                return Ok(parts);
            }
        }
        let res = self.http.send(HttpRequest::new("GET", format!("{}/v1/health", self.base))).await.map_err(|_| StoreError::Network)?;
        if res.status != 200 {
            return Err(store_error(&res));
        }
        let parts = res.json()["version"].as_u64().unwrap_or(1) >= PARTS_VERSION;
        *self.parts.lock().unwrap() = Some((parts, Instant::now()));
        Ok(parts)
    }

    async fn put(&self, path: &str, mode: &str, data: &[u8]) -> Result<(), StoreError> {
        let limit = if path.ends_with(".json") { MAX_JSON } else { MAX_FILE };
        if data.len() > limit {
            return Err(StoreError::TooLarge);
        }
        if data.len() > PART {
            if self.takes_parts().await? {
                return self.put_parts(path, mode, data).await;
            }
            if data.len() > MAX_SINGLE {
                return Err(StoreError::TooLarge);
            }
        }
        let req = self
            .req("PUT", &format!("/v1/file?path={}&mode={mode}", enc(path)))
            .bytes("application/octet-stream", data.to_vec());
        self.call(req).await.map(|_| ())
    }

    /// An upload in parts: begin (the Worker checks path, mode, size and whether the path
    /// exists, and keeps each part's sha256), each part with its sha256 (tried again on its own
    /// after a network failure; the Worker stores it only when the bytes match), commit (the
    /// Worker checks every part is there and makes the file visible in one step). A failed
    /// upload is dropped. The whole file's sha256 is checked by the app that receives it.
    async fn put_parts(&self, path: &str, mode: &str, data: &[u8]) -> Result<(), StoreError> {
        let hashes: Vec<String> = data.chunks(PART).map(|c| hex(&Sha256::digest(c))).collect();
        let begin = json!({ "path": path, "mode": mode, "size": data.len(), "part_sha256": hashes });
        let v = self.call(self.req("POST", "/v1/upload").json(&begin)).await?.json();
        let id = v["id"].as_str().ok_or_else(|| StoreError::Other("bad upload answer".into()))?.to_string();
        let r = async {
            if v["part_size"].as_u64() != Some(PART as u64) {
                return Err(StoreError::Other("unexpected part size".into()));
            }
            for (n, chunk) in data.chunks(PART).enumerate() {
                let req = self
                    .req("PUT", &format!("/v1/upload/{id}/{n}"))
                    .header("X-Sha256", hashes[n].clone())
                    .bytes("application/octet-stream", chunk.to_vec());
                self.call_again(req).await?;
            }
            self.commit(&id, path, data.len()).await
        }
        .await;
        if r.is_err() {
            let _ = self.http.send(self.req("DELETE", &format!("/v1/upload/{id}"))).await;
        }
        r
    }

    /// The commit, tried again after a network failure. When a later try finds the upload gone,
    /// the first one may have arrived with its answer lost: the file in place with its size counts.
    async fn commit(&self, id: &str, path: &str, size: usize) -> Result<(), StoreError> {
        let mut last = StoreError::Network;
        for i in 0..TRIES {
            if i > 0 {
                tokio::time::sleep(self.pause * i).await;
            }
            match self.http.send(self.req("POST", &format!("/v1/upload/{id}/commit"))).await {
                Err(_) => last = StoreError::Network,
                Ok(res) if (200..300).contains(&res.status) => return Ok(()),
                Ok(res) if matches!(res.status, 500 | 502 | 503 | 504) => last = store_error(&res),
                Ok(res) if res.status == 404 && i > 0 => {
                    let there = self.list(path).await?.iter().any(|e| e.path == path && e.size == size as u64);
                    return if there { Ok(()) } else { Err(StoreError::Other("upload lost".into())) };
                }
                Ok(res) => return Err(store_error(&res)),
            }
        }
        Err(last)
    }
}

/// Maps a Worker answer that is not 2xx to the contract's error.
pub(crate) fn store_error(res: &HttpResponse) -> StoreError {
    let body = res.json();
    let code = body.get("error").and_then(|v| v.as_str()).unwrap_or("");
    match res.status {
        401 => StoreError::Removed,
        403 => StoreError::Unauthorized,
        404 => StoreError::NotFound,
        409 if code == "exists" => StoreError::AlreadyExists,
        410 if code == "link_renewed" => StoreError::LinkRenewed,
        413 => StoreError::TooLarge,
        400 | 409 | 410 | 416 | 422 => StoreError::Rejected,
        // 507 `storage_full` (a Worker before version 3 called it `quota`)
        507 => StoreError::StorageFull,
        429 => StoreError::Quota,
        // Cloudflare's own error pages (worker missing, not yet started) are not JSON
        s => StoreError::Other(if code.is_empty() { format!("HTTP {s}") } else { format!("HTTP {s}: {code}") }),
    }
}

#[async_trait]
impl Store for CloudflareStore {
    async fn list(&self, prefix: &str) -> Result<Vec<Entry>, StoreError> {
        let mut out = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let mut q = format!("/v1/list?prefix={}", enc(prefix));
            if let Some(a) = &after {
                q.push_str(&format!("&after={}", enc(a)));
            }
            let v = self.call(self.req("GET", &q)).await?.json();
            let files = v.get("files").and_then(|f| f.as_array()).ok_or_else(|| StoreError::Other("bad list answer".into()))?;
            for f in files {
                out.push(Entry {
                    path: f["path"].as_str().unwrap_or_default().to_string(),
                    size: f["size"].as_u64().unwrap_or(0),
                    written_at: f["written_at"].as_str().unwrap_or_default().to_string(),
                });
            }
            match v.get("next").and_then(|n| n.as_str()) {
                Some(n) => after = Some(n.to_string()),
                None => return Ok(out),
            }
        }
    }

    /// In parts of up to 4 MB, each tried again on its own after a network failure. A Worker
    /// before version 3 ignores `part` and sends the whole file at once.
    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        let url = |n: usize| format!("/v1/file?path={}&part={n}", enc(path));
        let first = self.call_again(self.req("GET", &url(0))).await?;
        let Some(parts) = first.header("x-parts").and_then(|v| v.parse::<usize>().ok()) else { return Ok(first.body) };
        let size = first.header("x-size").and_then(|v| v.parse::<usize>().ok()).ok_or_else(|| StoreError::Other("bad part answer".into()))?;
        if size > MAX_FILE {
            return Err(StoreError::TooLarge);
        }
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&first.body);
        for n in 1..parts {
            let res = self.call_again(self.req("GET", &url(n))).await?;
            if res.header("x-size").and_then(|v| v.parse::<usize>().ok()) != Some(size) {
                return Err(StoreError::Other("file changed while reading".into()));
            }
            out.extend_from_slice(&res.body);
        }
        if out.len() != size {
            return Err(StoreError::Other("file incomplete".into()));
        }
        Ok(out)
    }

    async fn write_new(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.put(path, "new", data).await
    }

    async fn write_own(&self, path: &str, data: &[u8]) -> Result<(), StoreError> {
        self.put(path, "own", data).await
    }

    async fn delete(&self, path: &str) -> Result<(), StoreError> {
        match self.call(self.req("DELETE", &format!("/v1/file?path={}", enc(path)))).await {
            Ok(_) | Err(StoreError::NotFound) => Ok(()),
            Err(e) => Err(e),
        }
    }

    async fn now(&self) -> Result<String, StoreError> {
        let v = self.call(self.req("GET", "/v1/now")).await?.json();
        v["now"].as_str().map(str::to_string).ok_or_else(|| StoreError::Other("bad now answer".into()))
    }

    /// 200 MB; 20 MB while the Worker runs code from before version 3 (until the creator's app
    /// updates it).
    async fn file_limit(&self) -> Result<FileLimit, StoreError> {
        Ok(if self.takes_parts().await? {
            FileLimit { max: MAX_FILE as u64, needs_update: false }
        } else {
            FileLimit { max: MAX_SINGLE as u64, needs_update: true }
        })
    }
}

#[async_trait]
impl CrewStore for CloudflareStore {
    async fn managers(&self) -> Result<Vec<String>, StoreError> {
        let v = self.call(self.req("GET", "/v1/members")).await?.json();
        Ok(v["members"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter(|m| m["manager"].as_bool() == Some(true))
                    .filter_map(|m| m["device"].as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn make_manager(&self, device: &str) -> Result<(), StoreError> {
        self.call(self.req("POST", &format!("/v1/members/{}/manager", enc(device)))).await.map(|_| ())
    }

    /// `Rejected` when this device is the last manager.
    async fn step_down(&self) -> Result<(), StoreError> {
        self.call(self.req("DELETE", &format!("/v1/members/{}/manager", enc(&self.device)))).await.map(|_| ())
    }

    /// Also used to leave the crew (`device` = this device). `Rejected` for the last manager.
    async fn remove_member(&self, device: &str) -> Result<(), StoreError> {
        self.call(self.req("DELETE", &format!("/v1/members/{}", enc(device)))).await.map(|_| ())
    }

    async fn renew_invite(&self) -> Result<String, StoreError> {
        let v = self.call(self.req("POST", "/v1/invite").json(&json!({}))).await?.json();
        let code = v["join_code"].as_str().ok_or_else(|| StoreError::Other("bad invite answer".into()))?;
        Ok(link::invite_link(&self.host, code))
    }

    /// From `GET /v1/usage` (Worker version 3 and later, managers only): `None` for members and
    /// for an older Worker.
    async fn usage(&self) -> Result<Option<StoreUsage>, StoreError> {
        let v = match self.call(self.req("GET", "/v1/usage")).await {
            Ok(res) => res.json(),
            Err(StoreError::Unauthorized | StoreError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        let used = v["used_bytes"].as_u64().ok_or_else(|| StoreError::Other("bad usage answer".into()))?;
        let worlds = v["worlds"]
            .as_array()
            .map(|a| a.iter().filter_map(|w| Some((w["world"].as_str()?.to_string(), w["bytes"].as_u64()?))).collect())
            .unwrap_or_default();
        Ok(Some(StoreUsage { used_bytes: used, limit_bytes: STORAGE_LIMIT, worlds }))
    }

    /// `None` for members who are not managers, and for a manager who did not make the
    /// current link (the Worker keeps the code only for the manager who made it).
    async fn invite_link(&self) -> Result<Option<String>, StoreError> {
        match self.call(self.req("GET", "/v1/invite")).await {
            Ok(res) => Ok(res.json()["join_code"].as_str().map(|c| link::invite_link(&self.host, c))),
            Err(StoreError::Unauthorized) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake::{ok, FakeHttp};

    fn status(s: u16, error: &str) -> HttpResponse {
        HttpResponse { status: s, body: serde_json::to_vec(&json!({ "error": error })).unwrap(), headers: vec![] }
    }

    #[test]
    fn worker_answers_map_to_store_errors() {
        assert_eq!(store_error(&status(401, "unknown_key")), StoreError::Removed);
        assert_eq!(store_error(&status(403, "not_own_path")), StoreError::Unauthorized);
        assert_eq!(store_error(&status(404, "not_found")), StoreError::NotFound);
        assert_eq!(store_error(&status(409, "exists")), StoreError::AlreadyExists);
        assert_eq!(store_error(&status(409, "last_manager")), StoreError::Rejected);
        assert_eq!(store_error(&status(410, "link_renewed")), StoreError::LinkRenewed);
        assert_eq!(store_error(&status(413, "too_large")), StoreError::TooLarge);
        assert_eq!(store_error(&status(422, "not_a_save")), StoreError::Rejected);
        assert_eq!(store_error(&status(507, "storage_full")), StoreError::StorageFull);
        assert_eq!(store_error(&status(507, "quota")), StoreError::StorageFull, "a version-2 Worker's name for it");
        assert_eq!(store_error(&status(429, "quota")), StoreError::Quota);
        assert_eq!(store_error(&status(416, "bad_part")), StoreError::Rejected);
        assert_eq!(
            store_error(&HttpResponse { status: 502, body: b"<html>".to_vec(), headers: vec![] }),
            StoreError::Other("HTTP 502".into())
        );
    }

    #[tokio::test]
    async fn list_follows_pages_and_sends_the_key() {
        let fake = Arc::new(FakeHttp::new(|r| {
            assert_eq!(r.header_value("Authorization"), Some("Bearer K"));
            if r.url.contains("after=") {
                assert!(r.url.ends_with("/v1/list?prefix=worlds/W%20x/&after=worlds/a"));
                ok(200, json!({ "files": [{ "path": "worlds/b", "size": 2, "written_at": "T2" }], "next": null }))
            } else {
                ok(200, json!({ "files": [{ "path": "worlds/a", "size": 1, "written_at": "T1" }], "next": "worlds/a" }))
            }
        }));
        let s = CloudflareStore::new(fake.clone(), "crew.example.workers.dev", "K", "D");
        let e = s.list("worlds/W x/").await.unwrap();
        assert_eq!(e.iter().map(|e| e.path.as_str()).collect::<Vec<_>>(), ["worlds/a", "worlds/b"]);
        assert_eq!(e[1].size, 2);
        assert!(fake.calls()[0].starts_with("GET https://crew.example.workers.dev/v1/list"));
    }

    #[tokio::test]
    async fn network_failure_is_network_and_missing_delete_is_fine() {
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| Err("dns".into()))), "h.workers.dev", "K", "D");
        assert_eq!(s.read("crew.json").await, Err(StoreError::Network));
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| ok(404, json!({"error":"not_found"})))), "h.workers.dev", "K", "D");
        assert_eq!(s.delete("worlds/W/v/x.json").await, Ok(()));
    }

    fn quick(fake: Arc<FakeHttp>) -> CloudflareStore {
        let mut s = CloudflareStore::new(fake, "h.workers.dev", "K", "D");
        s.pause = Duration::ZERO;
        s
    }

    fn save(size: usize) -> Vec<u8> {
        let mut v: Vec<u8> = (0..size).map(|i| (i % 251) as u8).collect();
        v[..8].copy_from_slice(b"DIGSAVEG");
        v
    }

    fn health(version: u64) -> Result<HttpResponse, String> {
        ok(200, json!({ "app": "dirttown-crew", "version": version }))
    }

    #[tokio::test]
    async fn a_large_file_goes_up_in_parts_and_a_lost_part_is_sent_again() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let data = save(9 * 1024 * 1024 + 5);
        let hashes: Vec<String> = data.chunks(PART).map(|c| hex(&Sha256::digest(c))).collect();
        let drops = Arc::new(AtomicU32::new(1));
        let d = drops.clone();
        let fake = Arc::new(FakeHttp::new(move |r| match (r.method, r.url.trim_start_matches("https://h.workers.dev")) {
            ("GET", "/v1/health") => health(3),
            ("POST", "/v1/upload") => {
                let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                assert!(["worlds/W/blobs/x.save", "worlds/W/blobs/y.save"].contains(&v["path"].as_str().unwrap()));
                assert_eq!(v["mode"], "new");
                assert_eq!(v["size"], 9 * 1024 * 1024 + 5);
                assert_eq!(v["part_sha256"], json!(hashes));
                ok(201, json!({ "id": "U1", "part_size": PART }))
            }
            // the second part's first try gets no answer
            ("PUT", "/v1/upload/U1/1") if d.fetch_sub(1, Ordering::SeqCst) == 1 => Err("reset".into()),
            ("PUT", p) if p.starts_with("/v1/upload/U1/") => {
                // each part carries its own sha256
                let n: usize = p.rsplit('/').next().unwrap().parse().unwrap();
                assert_eq!(r.header_value("X-Sha256"), Some(hex(&Sha256::digest(&r.body)).as_str()));
                assert_eq!(r.header_value("X-Sha256"), Some(hashes[n].as_str()));
                ok(204, json!(null))
            }
            ("POST", "/v1/upload/U1/commit") => ok(201, json!(null)),
            ("PUT", u) if u.starts_with("/v1/file?") => ok(201, json!(null)),
            (m, u) => Err(format!("unexpected {m} {u}")),
        }));
        let s = quick(fake.clone());
        s.write_new("worlds/W/blobs/x.save", &data).await.unwrap();
        let calls: Vec<String> = fake.calls().iter().map(|c| c.replace("https://h.workers.dev", "")).collect();
        assert_eq!(calls, [
            "GET /v1/health", "POST /v1/upload", "PUT /v1/upload/U1/0", "PUT /v1/upload/U1/1", "PUT /v1/upload/U1/1",
            "PUT /v1/upload/U1/2", "POST /v1/upload/U1/commit",
        ]);
        let log = fake.log.lock().unwrap();
        assert_eq!(log[2].body, data[..PART]);
        assert_eq!(log[5].body, data[2 * PART..]);
        assert!(log.iter().skip(1).all(|r| r.header_value("Authorization") == Some("Bearer K")));
        drop(log);
        // the Worker's version is asked once
        s.write_new("worlds/W/blobs/y.save", &data).await.unwrap();
        assert_eq!(fake.calls().iter().filter(|c| c.ends_with("/v1/health")).count(), 1);
        // small files: one request, as before
        s.write_new("worlds/W/v/a.json", b"{}").await.unwrap();
        assert!(fake.calls().last().unwrap().contains("/v1/file?path=worlds/W/v/a.json&mode=new"));
    }

    #[tokio::test]
    async fn a_failed_upload_is_dropped_and_storage_full_is_told() {
        let fake = Arc::new(FakeHttp::new(|r| match (r.method, r.url.trim_start_matches("https://h.workers.dev")) {
            ("GET", "/v1/health") => health(3),
            ("POST", "/v1/upload") => ok(201, json!({ "id": "U1", "part_size": PART })),
            ("PUT", "/v1/upload/U1/0") => ok(204, json!(null)),
            ("PUT", "/v1/upload/U1/1") => ok(507, json!({ "error": "storage_full" })),
            ("DELETE", "/v1/upload/U1") => ok(204, json!(null)),
            (m, u) => Err(format!("unexpected {m} {u}")),
        }));
        let s = quick(fake.clone());
        assert_eq!(s.write_new("worlds/W/blobs/x.save", &save(5 * 1024 * 1024)).await, Err(StoreError::StorageFull));
        assert!(fake.calls().last().unwrap().starts_with("DELETE https://h.workers.dev/v1/upload/U1"));
        // a part that never gets through: tried four times, then the network is to blame
        let fake = Arc::new(FakeHttp::new(|r| match (r.method, r.url.trim_start_matches("https://h.workers.dev")) {
            ("GET", "/v1/health") => health(3),
            ("POST", "/v1/upload") => ok(201, json!({ "id": "U2", "part_size": PART })),
            ("PUT", _) => Err("timeout".into()),
            ("DELETE", _) => Err("timeout".into()),
            (m, u) => Err(format!("unexpected {m} {u}")),
        }));
        let s = quick(fake.clone());
        assert_eq!(s.write_new("worlds/W/blobs/x.save", &save(5 * 1024 * 1024)).await, Err(StoreError::Network));
        assert_eq!(fake.calls().iter().filter(|c| c.starts_with("PUT")).count(), 4);
    }

    #[tokio::test]
    async fn a_commit_whose_answer_was_lost_counts_when_the_file_is_there() {
        use std::sync::atomic::{AtomicU32, Ordering};
        let commits = Arc::new(AtomicU32::new(0));
        let c = commits.clone();
        let size = 5 * 1024 * 1024;
        let fake = Arc::new(FakeHttp::new(move |r| match (r.method, r.url.trim_start_matches("https://h.workers.dev")) {
            ("GET", "/v1/health") => health(3),
            ("POST", "/v1/upload") => ok(201, json!({ "id": "U1", "part_size": PART })),
            ("PUT", _) => ok(204, json!(null)),
            ("POST", "/v1/upload/U1/commit") if c.fetch_add(1, Ordering::SeqCst) == 0 => Err("reset".into()),
            ("POST", "/v1/upload/U1/commit") => ok(404, json!({ "error": "no_upload" })),
            ("GET", u) if u.starts_with("/v1/list") => {
                ok(200, json!({ "files": [{ "path": "worlds/W/blobs/x.save", "size": size, "written_at": "T" }], "next": null }))
            }
            (m, u) => Err(format!("unexpected {m} {u}")),
        }));
        quick(fake).write_new("worlds/W/blobs/x.save", &save(size)).await.unwrap();
    }

    #[tokio::test]
    async fn a_worker_before_version_3_takes_single_requests_up_to_20_mb_and_needs_an_update_for_more() {
        let fake = Arc::new(FakeHttp::new(|r| match (r.method, r.url.trim_start_matches("https://h.workers.dev")) {
            ("GET", "/v1/health") => health(2),
            ("PUT", u) if u.starts_with("/v1/file?") => ok(201, json!(null)),
            (m, u) => Err(format!("unexpected {m} {u}")),
        }));
        let s = quick(fake.clone());
        // 25 MB: refused here, nothing sent
        assert_eq!(s.write_new("worlds/W/blobs/x.save", &save(25 * 1024 * 1024)).await, Err(StoreError::TooLarge));
        assert_eq!(fake.calls(), ["GET https://h.workers.dev/v1/health"]);
        assert_eq!(s.file_limit().await, Ok(FileLimit { max: MAX_SINGLE as u64, needs_update: true }));
        // 20 MB: one request, as a 0.1.8 app sends it
        s.write_new("worlds/W/blobs/y.save", &save(MAX_SINGLE)).await.unwrap();
        let log = fake.log.lock().unwrap();
        let put = log.last().unwrap();
        assert!(put.url.ends_with("/v1/file?path=worlds/W/blobs/y.save&mode=new"));
        assert_eq!(put.body.len(), MAX_SINGLE);
        drop(log);
        // above 200 MB: refused for every Worker
        assert_eq!(s.write_new("worlds/W/blobs/z.save", &vec![0u8; MAX_FILE + 1]).await, Err(StoreError::TooLarge));
        // the Worker was updated: seen once the answer is older than a minute
        let fake3 = Arc::new(FakeHttp::new(|_| health(3)));
        let s3 = quick(fake3);
        *s3.parts.lock().unwrap() = Some((false, Instant::now() - RECHECK));
        assert_eq!(s3.file_limit().await, Ok(FileLimit { max: MAX_FILE as u64, needs_update: false }));
    }

    #[tokio::test]
    async fn reads_come_in_parts_from_version_3_and_whole_from_version_2() {
        let data = save(9 * 1024 * 1024);
        let d = data.clone();
        let fake = Arc::new(FakeHttp::new(move |r| {
            let n: usize = r.url.rsplit("part=").next().unwrap().parse().unwrap();
            let body = d[n * PART..((n + 1) * PART).min(d.len())].to_vec();
            let headers = vec![("x-size".into(), d.len().to_string()), ("x-parts".into(), "3".into())];
            Ok(HttpResponse { status: 200, body, headers })
        }));
        let s = quick(fake.clone());
        assert!(s.read("worlds/W/blobs/x.save").await.unwrap() == data);
        assert_eq!(fake.calls().len(), 3);
        assert!(fake.calls()[2].ends_with("/v1/file?path=worlds/W/blobs/x.save&part=2"));
        // a version-2 Worker ignores `part` and sends the whole file
        let d2 = data.clone();
        let s2 = quick(Arc::new(FakeHttp::new(move |_| Ok(HttpResponse { status: 200, body: d2.clone(), headers: vec![] }))));
        assert!(s2.read("worlds/W/blobs/x.save").await.unwrap() == data);
        // a file above 20 MB asked for whole (as a 0.1.8 app does) is refused: too large
        let s3 = quick(Arc::new(FakeHttp::new(|_| ok(413, json!({ "error": "too_large" })))));
        assert_eq!(s3.read("worlds/W/blobs/x.save").await, Err(StoreError::TooLarge));
    }

    #[tokio::test]
    async fn usage_is_read_for_managers_with_the_plan_limit() {
        let s = quick(Arc::new(FakeHttp::new(|r| {
            assert!(r.url.ends_with("/v1/usage"));
            ok(200, json!({ "used_bytes": 350_000_000u64, "staged_bytes": 0, "database_bytes": 351_000_000u64,
                "worlds": [{ "world": "W1", "bytes": 300_000_000u64 }, { "world": "W2", "bytes": 50_000_000u64 }] }))
        })));
        assert_eq!(
            s.usage().await,
            Ok(Some(StoreUsage { used_bytes: 350_000_000, limit_bytes: STORAGE_LIMIT, worlds: vec![("W1".into(), 300_000_000), ("W2".into(), 50_000_000)] }))
        );
        // members (403) and Workers before version 3 (404): nothing to show
        let s = quick(Arc::new(FakeHttp::new(|_| ok(403, json!({ "error": "not_manager" })))));
        assert_eq!(s.usage().await, Ok(None));
        let s = quick(Arc::new(FakeHttp::new(|_| ok(404, json!({ "error": "not_found" })))));
        assert_eq!(s.usage().await, Ok(None));
        let s = quick(Arc::new(FakeHttp::new(|_| Err("dns".into()))));
        assert_eq!(s.usage().await, Err(StoreError::Network));
    }

    #[tokio::test]
    async fn invite_link_is_none_for_members() {
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| ok(403, json!({"error":"not_manager"})))), "h.workers.dev", "K", "D");
        assert_eq!(s.invite_link().await, Ok(None));
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| ok(200, json!({"join_code":"ABC"})))), "h.workers.dev", "K", "D");
        assert_eq!(s.invite_link().await, Ok(Some("dirttown-sync://join/cf/h.workers.dev#ABC".into())));
    }
}
