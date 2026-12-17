//! Crew storage in a Cloudflare Worker (spec §5.3).
//!
//! - [`CloudflareConnector`]: the [`Connector`] for crew Workers: creates a crew by deploying
//!   the Worker into the creator's account, previews and joins invite links, reconnects.
//! - [`CloudflareStore`]: a connected crew ([`dts_api::CrewStore`]) over the Worker's HTTP API.
//!
//! The Worker's code (`worker/src/worker.js`) is embedded at build time.

mod http;
mod link;
mod setup;
mod store;

pub use http::{Http, HttpRequest, HttpResponse, ReqwestHttp};
pub use link::{crew_id, invite_link, parse_link, LINK_PREFIX};
pub use setup::Wait;
pub use store::{CloudflareStore, STORAGE_LIMIT};

use async_trait::async_trait;
use dts_api::{ActionError, Connected, Connector, CrewAddress, CrewStore, JoinPreview, Store, StoreError, StoreKind};
use serde_json::json;
use std::sync::Arc;

/// The Worker module uploaded at setup.
pub const WORKER_JS: &str = include_str!("../../../worker/src/worker.js");
/// Version of the embedded Worker (`/v1/health` answers it); keep in step with `worker.js`.
pub const WORKER_VERSION: u32 = 3;

pub const CLOUDFLARE_API: &str = "https://api.cloudflare.com/client/v4";

/// Cloudflare's token page with the two permissions the setup needs already filled in
/// (Account · Workers Scripts · Edit, Account · Account Settings · Read).
pub const TOKEN_PAGE_URL: &str = "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%2C%7B%22key%22%3A%22account_settings%22%2C%22type%22%3A%22read%22%7D%5D&accountId=%2A&zoneId=all&name=Dirt%20Town%20Sync";

/// Failures of the setup, as `ActionError::Other(<one of these>)`; the window turns them into
/// text. Network failures come as `ActionError::Store(StoreError::Network)`.
pub mod errors {
    /// The token is wrong, expired or disabled.
    pub const BAD_TOKEN: &str = "cloudflare_bad_token";
    /// Followed by the missing permission's name as Cloudflare's token page shows it,
    /// e.g. `cloudflare_missing_permission:Workers Scripts Edit`.
    pub const MISSING_PERMISSION: &str = "cloudflare_missing_permission:";
    /// The Worker was deployed but did not answer on its workers.dev address in time.
    pub const NOT_ANSWERING: &str = "cloudflare_not_answering";
    /// Followed by Cloudflare's status and messages; anything else the API refused.
    pub const API: &str = "cloudflare_api:";
}

pub struct CloudflareConnector {
    http: Arc<dyn Http>,
    api_base: String,
    wait: Wait,
}

impl Default for CloudflareConnector {
    fn default() -> Self {
        Self::new()
    }
}

impl CloudflareConnector {
    pub fn new() -> Self {
        Self::with_http(Arc::new(ReqwestHttp::new()), CLOUDFLARE_API, Wait::default())
    }

    /// For tests: another HTTP client, API base or waiting time.
    pub fn with_http(http: Arc<dyn Http>, api_base: &str, wait: Wait) -> Self {
        Self { http, api_base: api_base.to_string(), wait }
    }

    fn store(&self, host: &str, key: &str, device: &str) -> Arc<CloudflareStore> {
        Arc::new(CloudflareStore::new(self.http.clone(), host, key, device))
    }

    fn address(name: &str, host: &str, created_by_me: bool) -> CrewAddress {
        CrewAddress {
            crew: crew_id(host),
            name: name.to_string(),
            kind: StoreKind::Cloudflare,
            address: host.to_string(),
            created_by_me,
        }
    }

    async fn post_public(&self, host: &str, path: &str, body: serde_json::Value) -> Result<serde_json::Value, ActionError> {
        self.post(HttpRequest::new("POST", format!("{}{path}", link::base_url(host))).json(&body)).await
    }

    async fn post(&self, req: HttpRequest) -> Result<serde_json::Value, ActionError> {
        let res = self.http.send(req).await.map_err(|_| ActionError::Store(StoreError::Network))?;
        match res.status {
            200 | 201 => Ok(res.json()),
            403 | 404 => Err(ActionError::BadLink),
            _ => Err(ActionError::Store(store::store_error(&res))),
        }
    }

    /// Last step of the setup, against a Worker that already answers: makes the creator's key
    /// and the first join code with the one-time setup secret, and writes `crew.json`.
    /// Used by [`Connector::create`]; public for tests against a local Worker.
    pub async fn finish_setup(
        &self,
        host: &str,
        setup_secret: &str,
        crew_name: &str,
        device: &str,
        member_name: &str,
    ) -> Result<(Connected, String), ActionError> {
        let req = HttpRequest::new("POST", format!("{}/v1/setup", link::base_url(host)))
            .header("X-Setup-Secret", setup_secret)
            .json(&json!({ "device": device, "name": member_name, "crew_name": crew_name }));
        let res = self.http.send(req).await.map_err(|_| ActionError::Store(StoreError::Network))?;
        if res.status != 201 {
            return Err(match res.status {
                403 | 410 => ActionError::NotAllowed,
                _ => ActionError::Store(store::store_error(&res)),
            });
        }
        let v = res.json();
        let (Some(key), Some(code)) = (v["key"].as_str(), v["join_code"].as_str()) else {
            return Err(ActionError::Other("cloudflare_api:bad setup answer".into()));
        };
        let store = self.store(host, key, device);
        let now = store.now().await?;
        let crew_json = json!({ "layout": 1, "name": crew_name, "created_at": now, "created_by": device });
        match store.write_new("crew.json", crew_json.to_string().as_bytes()).await {
            Ok(()) | Err(StoreError::AlreadyExists) => {}
            Err(e) => return Err(e.into()),
        }
        let link = invite_link(host, code);
        let connected = Connected { address: Self::address(crew_name, host, true), secret: key.to_string(), store };
        Ok((connected, link))
    }
}

#[async_trait]
impl Connector for CloudflareConnector {
    fn kind(&self) -> StoreKind {
        StoreKind::Cloudflare
    }

    fn handles(&self, link: &str) -> bool {
        link.trim().starts_with(LINK_PREFIX)
    }

    /// `credential` is the creator's Cloudflare API token. Progress steps: `checking_token`,
    /// `uploading`, `starting`, `ready`. The invite link is then `store.invite_link()`.
    async fn create(
        &self,
        name: &str,
        credential: &str,
        device: &str,
        member_name: &str,
        progress: &(dyn Fn(&str, f32) + Send + Sync),
    ) -> Result<Connected, ActionError> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 40 {
            return Err(ActionError::Other("crew name must be 1 to 40 characters".into()));
        }
        // async-trait gives `progress` one fixed lifetime; step names are 'static anyway
        let forward = |step: &'static str, f: f32| progress(step, f);
        let d = setup::deploy(self.http.as_ref(), &self.api_base, credential, name, self.wait, &forward).await?;
        progress("starting", 0.9);
        let (connected, _link) = self.finish_setup(&d.host, &d.setup_secret, name, device, member_name).await?;
        progress("ready", 1.0);
        Ok(connected)
    }

    async fn preview(&self, link: &str) -> Result<JoinPreview, ActionError> {
        let (host, code) = parse_link(link).ok_or(ActionError::BadLink)?;
        let v = self.post_public(&host, "/v1/preview", json!({ "join_code": code })).await?;
        Ok(JoinPreview {
            crew_name: v["crew_name"].as_str().unwrap_or_default().to_string(),
            members: v["members"]
                .as_array()
                .map(|a| a.iter().filter_map(|m| m.as_str().map(str::to_string)).collect())
                .unwrap_or_default(),
            worlds: v["worlds"].as_u64().unwrap_or(0) as u32,
        })
    }

    async fn join(&self, link: &str, device: &str, member_name: &str) -> Result<Connected, ActionError> {
        self.join_with(link, device, member_name, None).await
    }

    fn link_crew(&self, link: &str) -> Option<String> {
        parse_link(link).map(|(host, _)| crew_id(&host))
    }

    /// Sends the device's current key: the Worker keeps it instead of refusing the device ID.
    async fn rejoin(&self, link: &str, device: &str, member_name: &str, secret: &str) -> Result<Connected, ActionError> {
        self.join_with(link, device, member_name, Some(secret)).await
    }

    /// `credential` is the creator's Cloudflare API token, kept since the crew was created.
    async fn upgrade(&self, address: &CrewAddress, credential: &str) -> Result<bool, ActionError> {
        if address.kind != StoreKind::Cloudflare || !address.created_by_me {
            return Ok(false);
        }
        setup::upgrade(self.http.as_ref(), &self.api_base, credential, &address.address).await
    }

    /// No network call: a crew whose key was removed shows up as `StoreError::Removed` on the
    /// first request.
    async fn reconnect(&self, address: &CrewAddress, secret: &str, device: &str) -> Result<Arc<dyn CrewStore>, ActionError> {
        if address.kind != StoreKind::Cloudflare || address.address.is_empty() || secret.is_empty() {
            return Err(ActionError::BadLink);
        }
        Ok(self.store(&address.address, secret, device))
    }
}

impl CloudflareConnector {
    async fn join_with(&self, link: &str, device: &str, member_name: &str, key: Option<&str>) -> Result<Connected, ActionError> {
        let (host, code) = parse_link(link).ok_or(ActionError::BadLink)?;
        let mut req = HttpRequest::new("POST", format!("{}/v1/join", link::base_url(&host)))
            .json(&json!({ "join_code": code, "device": device, "name": member_name }));
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            req = req.header("Authorization", format!("Bearer {k}"));
        }
        let v = self.post(req).await?;
        let key = v["key"].as_str().ok_or_else(|| ActionError::Other("cloudflare_api:bad join answer".into()))?;
        let name = v["crew_name"].as_str().unwrap_or_default();
        Ok(Connected { address: Self::address(name, &host, false), secret: key.to_string(), store: self.store(&host, key, device) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake::{ok, FakeHttp};
    use std::time::Duration;

    #[tokio::test]
    async fn create_runs_setup_and_reports_ready() {
        let fake = Arc::new(FakeHttp::new(|r| {
            let u = r.url.as_str();
            let cf = |v: serde_json::Value| ok(200, json!({ "success": true, "errors": [], "result": v }));
            if u.ends_with("/user/tokens/verify") {
                cf(json!({ "status": "active" }))
            } else if u.ends_with("/accounts?per_page=50") {
                cf(json!([{ "id": "acc" }]))
            } else if u.ends_with("/workers/subdomain") {
                cf(json!({ "subdomain": "anna" }))
            } else if u.starts_with("https://api.test") {
                cf(json!({}))
            } else if u.ends_with("/v1/health") {
                ok(200, json!({ "app": "dirttown-crew" }))
            } else if u.ends_with("/v1/setup") {
                assert_eq!(r.header_value("X-Setup-Secret").map(str::len), Some(64));
                ok(201, json!({ "key": "KEY", "join_code": "CODE" }))
            } else if u.ends_with("/v1/now") {
                assert_eq!(r.header_value("Authorization"), Some("Bearer KEY"));
                ok(200, json!({ "now": "2026-12-13T18:00:00Z" }))
            } else if u.contains("/v1/file?path=crew.json&mode=new") {
                let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
                assert_eq!(v["name"], "Diggers");
                assert_eq!(v["created_by"], "DEV");
                ok(201, json!(null))
            } else if u.ends_with("/v1/invite") {
                ok(200, json!({ "join_code": "CODE" }))
            } else {
                Err(format!("unexpected {u}"))
            }
        }));
        let wait = Wait { interval: Duration::ZERO, limit: Duration::ZERO, limit_new_subdomain: Duration::ZERO };
        let c = CloudflareConnector::with_http(fake.clone(), "https://api.test", wait);
        let last = std::sync::Mutex::new(String::new());
        let progress = |s: &str, _: f32| *last.lock().unwrap() = s.to_string();
        let conn = c.create("Diggers", "tok", "DEV", "Anna", &progress).await.unwrap();
        assert_eq!(*last.lock().unwrap(), "ready");
        assert_eq!(conn.secret, "KEY");
        assert_eq!(conn.address.kind, StoreKind::Cloudflare);
        assert!(conn.address.created_by_me);
        assert!(conn.address.address.ends_with(".anna.workers.dev"));
        assert_eq!(conn.address.crew, crew_id(&conn.address.address));
        let link = conn.store.invite_link().await.unwrap().unwrap();
        assert!(c.handles(&link));
        assert_eq!(parse_link(&link).unwrap().0, conn.address.address);
    }

    #[tokio::test]
    async fn joining_again_sends_the_device_key_and_keeps_it() {
        let fake = Arc::new(FakeHttp::new(|r| {
            assert!(r.url.ends_with("/v1/join"));
            match r.header_value("Authorization") {
                Some("Bearer OLD") => ok(200, json!({ "key": "OLD", "crew_name": "Diggers", "manager": true })),
                _ => ok(409, json!({ "error": "device_taken" })),
            }
        }));
        let c = CloudflareConnector::with_http(fake.clone(), CLOUDFLARE_API, Wait::default());
        let link = "dirttown-sync://join/cf/dts-crew-ab12cd34.anna.workers.dev#CODE";
        assert_eq!(c.link_crew(link), Some(crew_id("dts-crew-ab12cd34.anna.workers.dev")));
        let conn = c.rejoin(link, "DEV", "Anna", "OLD").await.unwrap();
        assert_eq!(conn.secret, "OLD");
        // without the key, another device's ID is refused
        assert!(matches!(c.join(link, "DEV", "Mallory").await, Err(ActionError::Store(StoreError::Rejected))));
    }

    #[tokio::test]
    async fn join_errors() {
        let c = CloudflareConnector::with_http(
            Arc::new(FakeHttp::new(|r| {
                if r.url.contains("renewed") {
                    ok(410, json!({ "error": "link_renewed" }))
                } else {
                    ok(403, json!({ "error": "bad_code" }))
                }
            })),
            CLOUDFLARE_API,
            Wait::default(),
        );
        assert!(matches!(c.join("nonsense", "D", "N").await, Err(ActionError::BadLink)));
        assert!(matches!(c.join("dirttown-sync://join/cf/x.workers.dev#WRONG", "D", "N").await, Err(ActionError::BadLink)));
        assert!(matches!(
            c.preview("dirttown-sync://join/cf/renewed.workers.dev#OLD").await,
            Err(ActionError::Store(StoreError::LinkRenewed))
        ));
    }
}
