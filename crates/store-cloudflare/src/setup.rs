//! Deploying a crew Worker into the creator's Cloudflare account (spec §5.3, "Setup").

use crate::http::{hex, random_bytes, random_name, Http, HttpRequest, HttpResponse};
use crate::{errors, WORKER_JS, WORKER_VERSION};
use dts_api::{ActionError, StoreError};
use serde_json::{json, Value};
use std::time::Duration;

pub const COMPATIBILITY_DATE: &str = "2025-06-01";
const MODULE_NAME: &str = "worker.js";
pub(crate) const PERM_SCRIPTS: &str = "Workers Scripts Edit";
pub(crate) const PERM_ACCOUNT: &str = "Account Settings Read";

/// How long to wait for a new Worker to answer on its workers.dev address.
#[derive(Debug, Clone, Copy)]
pub struct Wait {
    pub interval: Duration,
    /// When the account already had a workers.dev subdomain.
    pub limit: Duration,
    /// When the subdomain was made just now (its DNS name is new).
    pub limit_new_subdomain: Duration,
}

impl Default for Wait {
    fn default() -> Self {
        Self {
            interval: Duration::from_secs(3),
            limit: Duration::from_secs(180),
            limit_new_subdomain: Duration::from_secs(420),
        }
    }
}

/// What the deploy produced: where the Worker answers and its one-time setup secret.
pub struct Deployed {
    pub host: String,
    pub setup_secret: String,
}

enum Fail {
    Network,
    Status(u16, Vec<(i64, String)>),
}

struct Api<'a> {
    http: &'a dyn Http,
    base: &'a str,
    token: &'a str,
}

impl Api<'_> {
    async fn send(&self, req: HttpRequest) -> Result<Value, Fail> {
        let req = req.header("Authorization", format!("Bearer {}", self.token));
        let res: HttpResponse = self.http.send(req).await.map_err(|_| Fail::Network)?;
        let v = res.json();
        let errors: Vec<(i64, String)> = v["errors"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|e| (e["code"].as_i64().unwrap_or(0), e["message"].as_str().unwrap_or("").to_string()))
                    .collect()
            })
            .unwrap_or_default();
        if (200..300).contains(&res.status) && v["success"].as_bool() != Some(false) {
            Ok(v["result"].clone())
        } else {
            Err(Fail::Status(res.status, errors))
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    async fn get(&self, path: &str) -> Result<Value, Fail> {
        self.send(HttpRequest::new("GET", self.url(path))).await
    }
}

/// Turns a failed Cloudflare API call into what the app shows. `perm` names the token
/// permission this call needs.
fn action_error(f: Fail, perm: &str) -> ActionError {
    match f {
        Fail::Network => ActionError::Store(StoreError::Network),
        // 1000: invalid API token; 6003/6111: malformed Authorization header; 9106: missing
        Fail::Status(_, ref e) if e.iter().any(|(c, _)| matches!(c, 1000 | 6003 | 6111 | 9106)) => {
            ActionError::Other(errors::BAD_TOKEN.into())
        }
        Fail::Status(401, _) => ActionError::Other(errors::BAD_TOKEN.into()),
        // 10000: authentication error, 9109: not allowed for this token
        Fail::Status(403, _) => ActionError::Other(format!("{}{perm}", errors::MISSING_PERMISSION)),
        Fail::Status(_, ref e) if e.iter().any(|(c, _)| matches!(c, 10000 | 9109)) => {
            ActionError::Other(format!("{}{perm}", errors::MISSING_PERMISSION))
        }
        Fail::Status(s, e) => {
            let detail = e.iter().map(|(c, m)| format!("{c} {m}")).collect::<Vec<_>>().join("; ");
            ActionError::Other(format!("{}HTTP {s} {detail}", errors::API))
        }
    }
}

/// Subdomain label from the crew name: lower-case letters, digits and dashes, plus a random suffix.
pub fn subdomain_for(crew_name: &str) -> String {
    let mut slug = String::new();
    for c in crew_name.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
        if slug.len() >= 24 {
            break;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "crew" } else { slug };
    format!("{slug}-{}", random_name(5))
}

pub fn script_name() -> String {
    format!("dts-crew-{}", random_name(8))
}

/// The multipart body of the script upload: metadata (bindings, migration) and the module.
pub fn upload_body(setup_secret: &str) -> (String, Vec<u8>) {
    script_body(json!({
        "main_module": MODULE_NAME,
        "compatibility_date": COMPATIBILITY_DATE,
        "bindings": [
            { "type": "durable_object_namespace", "name": "CREW", "class_name": "Crew" },
            { "type": "secret_text", "name": "SETUP_SECRET", "text": setup_secret },
        ],
        "migrations": { "new_tag": "v1", "new_sqlite_classes": ["Crew"] },
    }))
}

/// The body that replaces a running crew Worker's code. The Durable Object keeps its class and
/// binding, so its data stays; its migration (`v1`) is applied already, so none is sent. The
/// setup secret was used once and is not carried over (the Worker refuses a second setup anyway).
pub fn upgrade_body() -> (String, Vec<u8>) {
    script_body(json!({
        "main_module": MODULE_NAME,
        "compatibility_date": COMPATIBILITY_DATE,
        "bindings": [
            { "type": "durable_object_namespace", "name": "CREW", "class_name": "Crew" },
        ],
    }))
}

fn script_body(metadata: Value) -> (String, Vec<u8>) {
    let boundary = format!("----dts{}", hex(&random_bytes::<12>()));
    let mut body = Vec::new();
    let mut part = |name: &str, ctype: &str, data: &[u8]| {
        body.extend_from_slice(
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"; filename=\"{name}\"\r\nContent-Type: {ctype}\r\n\r\n"
            )
            .as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(b"\r\n");
    };
    part("metadata", "application/json", metadata.to_string().as_bytes());
    part(MODULE_NAME, "application/javascript+module", WORKER_JS.as_bytes());
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

/// Steps 1–5 of the setup: token, account, subdomain, upload, workers.dev route, wait.
/// Progress steps: `checking_token`, `uploading`, `starting` (the caller reports `ready`).
pub async fn deploy(
    http: &dyn Http,
    api_base: &str,
    token: &str,
    crew_name: &str,
    wait: Wait,
    progress: &(dyn Fn(&'static str, f32) + Send + Sync),
) -> Result<Deployed, ActionError> {
    let token = token.trim();
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
        return Err(ActionError::Other(errors::BAD_TOKEN.into()));
    }
    let api = Api { http, base: api_base, token };

    // 1. the token, and the account it may use
    progress("checking_token", 0.05);
    let verified = match api.get("/user/tokens/verify").await {
        Ok(v) => {
            if v["status"].as_str().is_some_and(|s| s != "active") {
                return Err(ActionError::Other(errors::BAD_TOKEN.into()));
            }
            true
        }
        Err(Fail::Network) => return Err(ActionError::Store(StoreError::Network)),
        // An account-owned token fails the user check; listing accounts below still tells.
        Err(_) => false,
    };
    let accounts = match api.get("/accounts?per_page=50").await {
        Ok(v) => v,
        Err(f) if !verified => {
            return Err(match action_error(f, PERM_ACCOUNT) {
                ActionError::Store(e) => ActionError::Store(e),
                _ => ActionError::Other(errors::BAD_TOKEN.into()),
            })
        }
        Err(f) => return Err(action_error(f, PERM_ACCOUNT)),
    };
    // v0.1 takes the first account; the token page lets the creator limit the token to one.
    let account = accounts
        .as_array()
        .and_then(|a| a.first())
        .and_then(|a| a["id"].as_str())
        .map(str::to_string)
        .ok_or_else(|| ActionError::Other(format!("{}{PERM_ACCOUNT}", errors::MISSING_PERMISSION)))?;
    progress("checking_token", 0.15);

    // 2. the account's workers.dev subdomain, made when missing
    let mut new_subdomain = false;
    let sub_path = format!("/accounts/{account}/workers/subdomain");
    let subdomain = match api.get(&sub_path).await {
        Ok(v) if v["subdomain"].as_str().is_some_and(|s| !s.is_empty()) => v["subdomain"].as_str().unwrap().to_string(),
        Err(Fail::Network) => return Err(ActionError::Store(StoreError::Network)),
        Err(Fail::Status(403, e)) => return Err(action_error(Fail::Status(403, e), PERM_SCRIPTS)),
        _ => {
            let mut made = None;
            let mut last = None;
            for _ in 0..3 {
                let name = subdomain_for(crew_name);
                let req = HttpRequest::new("PUT", api.url(&sub_path)).json(&json!({ "subdomain": name }));
                match api.send(req).await {
                    Ok(v) => {
                        made = Some(v["subdomain"].as_str().unwrap_or(&name).to_string());
                        break;
                    }
                    // taken or refused name: try another suffix
                    Err(Fail::Status(s, e)) if s != 401 && s != 403 && s < 500 => last = Some(Fail::Status(s, e)),
                    Err(f) => return Err(action_error(f, PERM_SCRIPTS)),
                }
            }
            new_subdomain = true;
            match made {
                Some(s) => s,
                None => return Err(action_error(last.unwrap_or(Fail::Network), PERM_SCRIPTS)),
            }
        }
    };

    // 3. the Worker module with its Durable Object and the one-time setup secret
    progress("uploading", 0.25);
    let script = script_name();
    let setup_secret = hex(&random_bytes::<32>());
    let (ctype, body) = upload_body(&setup_secret);
    let req = HttpRequest::new("PUT", api.url(&format!("/accounts/{account}/workers/scripts/{script}"))).bytes(&ctype, body);
    api.send(req).await.map_err(|f| action_error(f, PERM_SCRIPTS))?;

    // 4. its workers.dev address
    progress("starting", 0.5);
    let req = HttpRequest::new("POST", api.url(&format!("/accounts/{account}/workers/scripts/{script}/subdomain")))
        .json(&json!({ "enabled": true, "previews_enabled": false }));
    api.send(req).await.map_err(|f| action_error(f, PERM_SCRIPTS))?;

    // 5. wait until it answers
    let host = format!("{script}.{subdomain}.workers.dev");
    let limit = if new_subdomain { wait.limit_new_subdomain } else { wait.limit };
    wait_until_up(http, &host, wait.interval, limit, progress).await?;
    Ok(Deployed { host, setup_secret })
}

/// The version a crew Worker reports at `/v1/health`, `None` when it doesn't answer as one.
async fn worker_version(http: &dyn Http, host: &str) -> Result<Option<u64>, ActionError> {
    let url = format!("{}/v1/health", crate::link::base_url(host));
    let res = http.send(HttpRequest::new("GET", url)).await.map_err(|_| ActionError::Store(StoreError::Network))?;
    let v = res.json();
    if res.status != 200 || v["app"].as_str() != Some("dirttown-crew") {
        return Ok(None);
    }
    // the first Worker reported `version: 1`; anything unreadable counts as that
    Ok(Some(v["version"].as_u64().unwrap_or(1)))
}

/// Replaces the code of the crew Worker at `host` with the embedded one when it reports an older
/// version. Same script, class and binding, so the crew's Durable Object and its data stay.
/// `Ok(false)`: already current (or not a crew Worker we can tell). Any failure leaves the
/// running Worker as it was; the caller tries again later.
pub async fn upgrade(http: &dyn Http, api_base: &str, token: &str, host: &str) -> Result<bool, ActionError> {
    match worker_version(http, host).await? {
        Some(v) if v < WORKER_VERSION as u64 => {}
        _ => return Ok(false),
    }
    let token = token.trim();
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_graphic()) {
        return Err(ActionError::Other(errors::BAD_TOKEN.into()));
    }
    let script = host.split('.').next().filter(|s| s.starts_with("dts-crew-")).ok_or(ActionError::BadLink)?;
    let api = Api { http, base: api_base, token };
    let accounts = api.get("/accounts?per_page=50").await.map_err(|f| action_error(f, PERM_ACCOUNT))?;
    // The script lives in one of the token's accounts; never upload into one that lacks it
    // (that would make a second, empty Worker).
    let mut owner = None;
    for id in accounts.as_array().into_iter().flatten().filter_map(|a| a["id"].as_str()) {
        let scripts = api.get(&format!("/accounts/{id}/workers/scripts")).await.map_err(|f| action_error(f, PERM_SCRIPTS))?;
        if scripts.as_array().into_iter().flatten().any(|s| s["id"].as_str() == Some(script)) {
            owner = Some(id.to_string());
            break;
        }
    }
    let account = owner.ok_or_else(|| ActionError::Other(format!("{}script {script} not found", errors::API)))?;
    let (ctype, body) = upgrade_body();
    let req = HttpRequest::new("PUT", api.url(&format!("/accounts/{account}/workers/scripts/{script}"))).bytes(&ctype, body);
    api.send(req).await.map_err(|f| action_error(f, PERM_SCRIPTS))?;
    Ok(true)
}

async fn wait_until_up(
    http: &dyn Http,
    host: &str,
    interval: Duration,
    limit: Duration,
    progress: &(dyn Fn(&'static str, f32) + Send + Sync),
) -> Result<(), ActionError> {
    let url = format!("{}/v1/health", crate::link::base_url(host));
    let start = tokio::time::Instant::now();
    loop {
        if let Ok(res) = http.send(HttpRequest::new("GET", url.clone())).await {
            if res.status == 200 && res.json()["app"].as_str() == Some("dirttown-crew") {
                return Ok(());
            }
        }
        let spent = start.elapsed();
        if spent >= limit {
            return Err(ActionError::Other(errors::NOT_ANSWERING.into()));
        }
        progress("starting", 0.5 + 0.35 * (spent.as_secs_f32() / limit.as_secs_f32().max(1.0)));
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::fake::{ok, FakeHttp};
    use std::sync::Mutex;

    const API: &str = "https://api.test/client/v4";

    fn quick() -> Wait {
        Wait { interval: Duration::ZERO, limit: Duration::from_millis(50), limit_new_subdomain: Duration::from_millis(50) }
    }

    fn cf_ok(result: Value) -> Result<HttpResponse, String> {
        ok(200, json!({ "success": true, "errors": [], "messages": [], "result": result }))
    }

    fn cf_err(status: u16, code: i64, msg: &str) -> Result<HttpResponse, String> {
        ok(status, json!({ "success": false, "errors": [{ "code": code, "message": msg }], "messages": [], "result": null }))
    }

    /// A Cloudflare account that answers every setup call; `over` may replace answers.
    fn account(
        over: impl Fn(&HttpRequest) -> Option<Result<HttpResponse, String>> + Send + Sync + 'static,
    ) -> FakeHttp {
        FakeHttp::new(move |r| {
            if let Some(res) = over(r) {
                return res;
            }
            let path = r.url.strip_prefix(API).unwrap_or(&r.url);
            match (r.method, path) {
                ("GET", "/user/tokens/verify") => cf_ok(json!({ "id": "t", "status": "active" })),
                ("GET", "/accounts?per_page=50") => cf_ok(json!([{ "id": "acc1", "name": "Anna" }])),
                ("GET", "/accounts/acc1/workers/subdomain") => cf_ok(json!({ "subdomain": "anna" })),
                ("PUT", p) if p.starts_with("/accounts/acc1/workers/scripts/dts-crew-") => cf_ok(json!({ "id": "x" })),
                ("POST", p) if p.ends_with("/subdomain") => cf_ok(json!({ "enabled": true })),
                ("GET", u) if u.ends_with(".anna.workers.dev/v1/health") || u.contains(".workers.dev/v1/health") => {
                    ok(200, json!({ "app": "dirttown-crew", "version": 1 }))
                }
                _ => Err(format!("unexpected {} {}", r.method, r.url)),
            }
        })
    }

    async fn run(fake: &FakeHttp, token: &str) -> (Result<Deployed, ActionError>, Vec<String>) {
        let steps = Mutex::new(Vec::new());
        let progress = |s: &str, _f: f32| {
            let mut v = steps.lock().unwrap();
            if v.last().map(String::as_str) != Some(s) {
                v.push(s.to_string());
            }
        };
        let r = deploy(fake, API, token, "Sunday Diggers!", quick(), &progress).await;
        (r, steps.into_inner().unwrap())
    }

    #[tokio::test]
    async fn deploys_with_the_right_requests() {
        let fake = account(|_| None);
        let (r, steps) = run(&fake, "tok").await;
        let d = r.unwrap();
        assert!(d.host.starts_with("dts-crew-") && d.host.ends_with(".anna.workers.dev"), "{}", d.host);
        assert_eq!(d.setup_secret.len(), 64);
        assert_eq!(steps, ["checking_token", "uploading", "starting"]);

        let log = fake.log.lock().unwrap();
        assert!(log.iter().filter(|r| r.url.starts_with(API)).all(|r| r.header_value("Authorization") == Some("Bearer tok")));
        let calls: Vec<String> = log.iter().map(|r| format!("{} {}", r.method, r.url.replace(API, ""))).collect();
        let script = d.host.split('.').next().unwrap();
        assert_eq!(calls[..5], [
            "GET /user/tokens/verify".to_string(),
            "GET /accounts?per_page=50".into(),
            "GET /accounts/acc1/workers/subdomain".into(),
            format!("PUT /accounts/acc1/workers/scripts/{script}"),
            format!("POST /accounts/acc1/workers/scripts/{script}/subdomain"),
        ]);
        assert_eq!(calls[5], format!("GET https://{}/v1/health", d.host));

        // the upload: multipart with metadata (DO binding, SQLite migration, secret) and the module
        let up = &log[3];
        let ctype = up.header_value("Content-Type").unwrap();
        assert!(ctype.starts_with("multipart/form-data; boundary="));
        let body = String::from_utf8(up.body.clone()).unwrap();
        let meta_start = body.find("Content-Type: application/json\r\n\r\n").unwrap() + 34;
        let meta: Value = serde_json::from_str(&body[meta_start..body[meta_start..].find("\r\n").unwrap() + meta_start]).unwrap();
        assert_eq!(meta["main_module"], "worker.js");
        assert_eq!(meta["migrations"], json!({ "new_tag": "v1", "new_sqlite_classes": ["Crew"] }));
        assert_eq!(meta["bindings"][0], json!({ "type": "durable_object_namespace", "name": "CREW", "class_name": "Crew" }));
        assert_eq!(meta["bindings"][1]["type"], "secret_text");
        assert_eq!(meta["bindings"][1]["text"], d.setup_secret.as_str());
        assert!(body.contains("name=\"worker.js\"; filename=\"worker.js\"\r\nContent-Type: application/javascript+module"));
        assert!(body.contains("export class Crew extends DurableObject"));
        assert_eq!(serde_json::from_slice::<Value>(&log[4].body).unwrap(), json!({ "enabled": true, "previews_enabled": false }));
    }

    #[tokio::test]
    async fn makes_a_subdomain_when_the_account_has_none() {
        let fake = account(|r| {
            if r.url.ends_with("/workers/subdomain") && r.method == "GET" {
                return Some(cf_err(404, 10007, "This account does not have a workers.dev subdomain"));
            }
            if r.url.ends_with("/workers/subdomain") && r.method == "PUT" {
                let v: Value = serde_json::from_slice(&r.body).unwrap();
                let name = v["subdomain"].as_str().unwrap().to_string();
                return Some(cf_ok(json!({ "subdomain": name })));
            }
            None
        });
        let (r, _) = run(&fake, "tok").await;
        let host = r.unwrap().host;
        let sub = host.split('.').nth(1).unwrap();
        assert!(sub.starts_with("sunday-diggers-") && sub.len() == "sunday-diggers-".len() + 5, "{sub}");
    }

    #[tokio::test]
    async fn bad_token() {
        let fake = account(|r| {
            (r.url.contains("/user/tokens/verify") || r.url.contains("/accounts"))
                .then(|| cf_err(401, 1000, "Invalid API Token"))
        });
        let (r, _) = run(&fake, "tok").await;
        assert_eq!(r.err().unwrap().to_string(), errors::BAD_TOKEN);
        let (r, _) = run(&account(|_| None), "  ").await;
        assert_eq!(r.err().unwrap().to_string(), errors::BAD_TOKEN);
    }

    #[tokio::test]
    async fn missing_permissions_are_named() {
        let fake = account(|r| r.url.ends_with("/accounts?per_page=50").then(|| cf_ok(json!([]))));
        let (r, _) = run(&fake, "tok").await;
        assert_eq!(r.err().unwrap().to_string(), format!("{}Account Settings Read", errors::MISSING_PERMISSION));

        let fake = account(|r| (r.method == "PUT").then(|| cf_err(403, 10000, "Authentication error")));
        let (r, steps) = run(&fake, "tok").await;
        assert_eq!(r.err().unwrap().to_string(), format!("{}Workers Scripts Edit", errors::MISSING_PERMISSION));
        assert_eq!(steps, ["checking_token", "uploading"]);
    }

    #[tokio::test]
    async fn network_failure_is_network() {
        let fake = FakeHttp::new(|_| Err("connection refused".into()));
        let (r, _) = run(&fake, "tok").await;
        assert!(matches!(r, Err(ActionError::Store(StoreError::Network))));
    }

    #[tokio::test]
    async fn worker_that_never_answers() {
        let fake = account(|r| r.url.ends_with("/v1/health").then(|| Err("dns".into())));
        let (r, _) = run(&fake, "tok").await;
        assert_eq!(r.err().unwrap().to_string(), errors::NOT_ANSWERING);
    }

    #[tokio::test]
    async fn other_api_errors_carry_cloudflare_detail() {
        let fake = account(|r| (r.method == "PUT").then(|| cf_err(400, 10021, "Uncaught SyntaxError")));
        let (r, _) = run(&fake, "tok").await;
        let e = r.err().unwrap().to_string();
        assert!(e.starts_with(errors::API) && e.contains("10021 Uncaught SyntaxError"), "{e}");
    }

    const HOST: &str = "dts-crew-ab12cd34.anna.workers.dev";

    /// An account holding the crew's script, whose Worker reports `version`; `over` may replace answers.
    fn running_crew(
        version: u64,
        over: impl Fn(&HttpRequest) -> Option<Result<HttpResponse, String>> + Send + Sync + 'static,
    ) -> FakeHttp {
        FakeHttp::new(move |r| {
            if let Some(res) = over(r) {
                return res;
            }
            let path = r.url.strip_prefix(API).unwrap_or(&r.url);
            match (r.method, path) {
                ("GET", "/accounts?per_page=50") => cf_ok(json!([{ "id": "other" }, { "id": "acc1" }])),
                ("GET", "/accounts/other/workers/scripts") => cf_ok(json!([{ "id": "something-else" }])),
                ("GET", "/accounts/acc1/workers/scripts") => cf_ok(json!([{ "id": "dts-crew-ab12cd34" }])),
                ("PUT", "/accounts/acc1/workers/scripts/dts-crew-ab12cd34") => cf_ok(json!({ "id": "dts-crew-ab12cd34" })),
                ("GET", u) if u == format!("https://{HOST}/v1/health") => ok(200, json!({ "app": "dirttown-crew", "version": version })),
                _ => Err(format!("unexpected {} {}", r.method, r.url)),
            }
        })
    }

    fn calls(fake: &FakeHttp) -> Vec<String> {
        fake.log.lock().unwrap().iter().map(|r| format!("{} {}", r.method, r.url.replace(API, ""))).collect()
    }

    #[tokio::test]
    async fn an_older_crew_worker_is_replaced_in_place_keeping_its_durable_object() {
        let fake = running_crew(1, |_| None);
        assert!(upgrade(&fake, API, "tok", HOST).await.unwrap());
        assert_eq!(calls(&fake), [
            format!("GET https://{HOST}/v1/health"),
            "GET /accounts?per_page=50".to_string(),
            "GET /accounts/other/workers/scripts".into(),
            "GET /accounts/acc1/workers/scripts".into(),
            "PUT /accounts/acc1/workers/scripts/dts-crew-ab12cd34".into(),
        ]);
        let log = fake.log.lock().unwrap();
        assert!(log[1..].iter().all(|r| r.header_value("Authorization") == Some("Bearer tok")));
        let up = &log[4];
        let body = String::from_utf8(up.body.clone()).unwrap();
        let meta_start = body.find("Content-Type: application/json\r\n\r\n").unwrap() + 34;
        let meta: Value = serde_json::from_str(&body[meta_start..body[meta_start..].find("\r\n").unwrap() + meta_start]).unwrap();
        // same module name, class and binding; no migration (v1 is applied), no setup secret
        assert_eq!(meta["main_module"], "worker.js");
        assert_eq!(meta["bindings"], json!([{ "type": "durable_object_namespace", "name": "CREW", "class_name": "Crew" }]));
        assert!(meta.get("migrations").is_none(), "{meta}");
        assert!(body.contains(&format!("const WORKER_VERSION = {WORKER_VERSION};")));
    }

    #[tokio::test]
    async fn a_version_2_crew_worker_becomes_version_3_in_place() {
        assert_eq!(WORKER_VERSION, 3);
        let fake = running_crew(2, |_| None);
        assert!(upgrade(&fake, API, "tok", HOST).await.unwrap());
        let c = calls(&fake);
        assert_eq!(c.last().unwrap(), "PUT /accounts/acc1/workers/scripts/dts-crew-ab12cd34");
        let log = fake.log.lock().unwrap();
        let body = String::from_utf8(log.last().unwrap().body.clone()).unwrap();
        let meta_start = body.find("Content-Type: application/json\r\n\r\n").unwrap() + 34;
        let meta: Value = serde_json::from_str(&body[meta_start..body[meta_start..].find("\r\n").unwrap() + meta_start]).unwrap();
        // the same Durable Object class and binding, no migration: its new tables and column are
        // made by the class itself (CREATE TABLE IF NOT EXISTS, ALTER TABLE once), the files stay
        assert_eq!(meta["bindings"], json!([{ "type": "durable_object_namespace", "name": "CREW", "class_name": "Crew" }]));
        assert!(meta.get("migrations").is_none(), "{meta}");
        assert!(body.contains("const WORKER_VERSION = 3;"));
        assert!(body.contains("POST /v1/upload"));
        assert!(body.contains("CREATE TABLE IF NOT EXISTS staged"));
        assert!(body.contains("ALTER TABLE meta ADD COLUMN content TEXT"));
    }

    #[tokio::test]
    async fn a_current_crew_worker_is_left_alone() {
        let fake = running_crew(WORKER_VERSION as u64, |_| None);
        assert!(!upgrade(&fake, API, "tok", HOST).await.unwrap());
        assert_eq!(calls(&fake), [format!("GET https://{HOST}/v1/health")]);
        // not answering as a crew Worker: nothing is uploaded either
        let fake = running_crew(1, |r| r.url.ends_with("/v1/health").then(|| ok(404, json!({}))));
        assert!(!upgrade(&fake, API, "tok", HOST).await.unwrap());
        assert_eq!(calls(&fake).len(), 1);
    }

    #[tokio::test]
    async fn a_failed_upgrade_is_reported_and_uploads_nothing_else() {
        // the upload is refused: an error, the running Worker stays
        let fake = running_crew(1, |r| (r.method == "PUT").then(|| cf_err(500, 10013, "internal")));
        let e = upgrade(&fake, API, "tok", HOST).await.unwrap_err().to_string();
        assert!(e.starts_with(errors::API), "{e}");
        // the script is in none of the token's accounts: never uploaded elsewhere
        let fake = running_crew(1, |r| r.url.ends_with("/acc1/workers/scripts").then(|| cf_ok(json!([]))));
        assert!(upgrade(&fake, API, "tok", HOST).await.is_err());
        assert!(calls(&fake).iter().all(|c| !c.starts_with("PUT")));
        // token revoked
        let fake = running_crew(1, |r| r.url.ends_with("/accounts?per_page=50").then(|| cf_err(401, 1000, "Invalid API Token")));
        assert_eq!(upgrade(&fake, API, "tok", HOST).await.unwrap_err().to_string(), errors::BAD_TOKEN);
        // the Worker can't be reached: network
        let fake = FakeHttp::new(|_| Err("dns".into()));
        assert!(matches!(upgrade(&fake, API, "tok", HOST).await, Err(ActionError::Store(StoreError::Network))));
    }

    #[test]
    fn names() {
        assert!(script_name().starts_with("dts-crew-") && script_name().len() == 17);
        assert!(subdomain_for("  ").starts_with("crew-"));
        assert!(subdomain_for("Die Buddler & Co.").starts_with("die-buddler-co-"));
    }
}
