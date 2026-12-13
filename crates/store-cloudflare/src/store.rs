//! A connected crew: the Worker's HTTP API (spec §5.3) as `Store` + `CrewStore`.

use crate::http::{enc, Http, HttpRequest, HttpResponse};
use crate::link;
use async_trait::async_trait;
use dts_api::{CrewStore, Entry, Store, StoreError};
use serde_json::json;
use std::sync::Arc;

/// The Worker's limits (worker.js): 20 MB per file, 64 KB per JSON file.
pub const MAX_FILE: usize = 20 * 1024 * 1024;
pub const MAX_JSON: usize = 64 * 1024;

pub struct CloudflareStore {
    http: Arc<dyn Http>,
    host: String,
    base: String,
    key: String,
    device: String,
}

impl CloudflareStore {
    pub(crate) fn new(http: Arc<dyn Http>, host: &str, key: &str, device: &str) -> Self {
        Self {
            http,
            host: host.to_string(),
            base: link::base_url(host),
            key: key.to_string(),
            device: device.to_string(),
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

    async fn put(&self, path: &str, mode: &str, data: &[u8]) -> Result<(), StoreError> {
        let limit = if path.ends_with(".json") { MAX_JSON } else { MAX_FILE };
        if data.len() > limit {
            return Err(StoreError::TooLarge);
        }
        let req = self
            .req("PUT", &format!("/v1/file?path={}&mode={mode}", enc(path)))
            .bytes("application/octet-stream", data.to_vec());
        self.call(req).await.map(|_| ())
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
        400 | 409 | 410 | 422 => StoreError::Rejected,
        429 | 507 => StoreError::Quota,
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

    async fn read(&self, path: &str) -> Result<Vec<u8>, StoreError> {
        Ok(self.call(self.req("GET", &format!("/v1/file?path={}", enc(path)))).await?.body)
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
        HttpResponse { status: s, body: serde_json::to_vec(&json!({ "error": error })).unwrap() }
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
        assert_eq!(store_error(&status(507, "quota")), StoreError::Quota);
        assert_eq!(store_error(&status(429, "")), StoreError::Quota);
        assert_eq!(
            store_error(&HttpResponse { status: 502, body: b"<html>".to_vec() }),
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

    #[tokio::test]
    async fn invite_link_is_none_for_members() {
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| ok(403, json!({"error":"not_manager"})))), "h.workers.dev", "K", "D");
        assert_eq!(s.invite_link().await, Ok(None));
        let s = CloudflareStore::new(Arc::new(FakeHttp::new(|_| ok(200, json!({"join_code":"ABC"})))), "h.workers.dev", "K", "D");
        assert_eq!(s.invite_link().await, Ok(Some("dirttown-sync://join/cf/h.workers.dev#ABC".into())));
    }
}
