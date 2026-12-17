//! The one HTTP seam of the crate: real requests go through `reqwest`, tests plug in a fake.

use async_trait::async_trait;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn new(method: &'static str, url: impl Into<String>) -> Self {
        Self { method, url: url.into(), headers: Vec::new(), body: Vec::new() }
    }

    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.push((name.to_string(), value.into()));
        self
    }

    pub fn json(self, value: &serde_json::Value) -> Self {
        let mut r = self.header("Content-Type", "application/json");
        r.body = serde_json::to_vec(value).expect("json");
        r
    }

    pub fn bytes(mut self, content_type: &str, body: Vec<u8>) -> Self {
        self = self.header("Content-Type", content_type);
        self.body = body;
        self
    }

    pub fn header_value(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, Clone, Default)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    /// Only the headers the crate reads (names in lower case): `x-size`, `x-parts`.
    pub headers: Vec<(String, String)>,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or(serde_json::Value::Null)
    }
}

/// Sends a request. `Err` means the request did not get an answer (network, DNS, TLS, timeout).
#[async_trait]
pub trait Http: Send + Sync {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, String>;
}

pub struct ReqwestHttp {
    client: reqwest::Client,
}

impl ReqwestHttp {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .dns_resolver(std::sync::Arc::new(DohFirst::new()))
            .connect_timeout(Duration::from_secs(15))
            // a 4 MB part of a save on a slow upload line
            .timeout(Duration::from_secs(600))
            .user_agent(concat!("dirttown-sync/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Self { client }
    }
}

impl Default for ReqwestHttp {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Http for ReqwestHttp {
    async fn send(&self, req: HttpRequest) -> Result<HttpResponse, String> {
        let method = reqwest::Method::from_bytes(req.method.as_bytes()).map_err(|e| e.to_string())?;
        let mut b = self.client.request(method, &req.url);
        // Small calls (listing, the time, member and version files) get a short limit, so one
        // stalled request can't hold up the crew checks for minutes; saves keep the long one.
        let carries_save = req.body.len() > 256 * 1024
            || req.url.contains("blobs%2F")
            || req.url.contains("blobs/")
            || req.url.contains("/v1/upload/");
        if !carries_save {
            b = b.timeout(Duration::from_secs(30));
        }
        for (n, v) in &req.headers {
            b = b.header(n.as_str(), v.as_str());
        }
        if !req.body.is_empty() || req.method == "PUT" || req.method == "POST" {
            b = b.body(req.body);
        }
        let res = b.send().await.map_err(|e| e.to_string())?;
        let status = res.status().as_u16();
        let headers = ["x-size", "x-parts"]
            .iter()
            .filter_map(|n| res.headers().get(*n).and_then(|v| v.to_str().ok()).map(|v| (n.to_string(), v.to_string())))
            .collect();
        let body = res.bytes().await.map_err(|e| e.to_string())?.to_vec();
        Ok(HttpResponse { status, body, headers })
    }
}

/// Percent-encodes a query value (paths are ASCII by the layout; this keeps `/` readable).
pub fn enc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn random_bytes<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("system random source");
    b
}

/// Random lower-case letters and digits.
pub fn random_name(len: usize) -> String {
    const A: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let bytes = random_bytes::<32>();
    bytes.iter().take(len).map(|b| A[(*b as usize) % A.len()] as char).collect()
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub mod fake {
    //! A fake server: a function from request to response, and a log of every request.
    use super::*;
    use std::sync::Mutex;

    type Handler = dyn Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync;

    pub struct FakeHttp {
        pub handler: Box<Handler>,
        pub log: Mutex<Vec<HttpRequest>>,
    }

    impl FakeHttp {
        pub fn new(f: impl Fn(&HttpRequest) -> Result<HttpResponse, String> + Send + Sync + 'static) -> Self {
            Self { handler: Box::new(f), log: Mutex::new(Vec::new()) }
        }

        pub fn calls(&self) -> Vec<String> {
            self.log.lock().unwrap().iter().map(|r| format!("{} {}", r.method, r.url)).collect()
        }
    }

    #[async_trait]
    impl Http for FakeHttp {
        async fn send(&self, req: HttpRequest) -> Result<HttpResponse, String> {
            let res = (self.handler)(&req);
            self.log.lock().unwrap().push(req);
            res
        }
    }

    pub fn ok(status: u16, body: serde_json::Value) -> Result<HttpResponse, String> {
        Ok(HttpResponse { status, body: serde_json::to_vec(&body).unwrap(), headers: vec![] })
    }
}

/// Resolves `*.workers.dev` names with Cloudflare's DNS over HTTPS first, then the system.
///
/// A crew's address exists only seconds before the app first asks for it. A home router that
/// asked too early caches "no such name" for many minutes (seen with a FRITZ!Box), so the new
/// crew looked dead although it answered. Asking Cloudflare's resolver directly avoids that;
/// every other name, and any failure, goes to the system resolver as usual.
struct DohFirst {
    doh: reqwest::Client,
}

impl DohFirst {
    fn new() -> Self {
        let doh = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(8))
            .build()
            .expect("doh client");
        Self { doh }
    }
}

async fn doh_lookup(doh: &reqwest::Client, name: &str) -> Option<Vec<std::net::SocketAddr>> {
    let mut out = Vec::new();
    for kind in ["A", "AAAA"] {
        let url = format!("https://1.1.1.1/dns-query?name={name}&type={kind}");
        let Ok(res) = doh.get(&url).header("accept", "application/dns-json").send().await else { continue };
        let Ok(body) = res.bytes().await else { continue };
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&body) else { continue };
        for a in v["Answer"].as_array().into_iter().flatten() {
            if let Some(ip) = a["data"].as_str().and_then(|d| d.parse::<std::net::IpAddr>().ok()) {
                out.push(std::net::SocketAddr::new(ip, 0));
            }
        }
        if !out.is_empty() {
            break;
        }
    }
    (!out.is_empty()).then_some(out)
}

impl reqwest::dns::Resolve for DohFirst {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let doh = self.doh.clone();
        let name = name.as_str().to_string();
        Box::pin(async move {
            if name.ends_with(".workers.dev") {
                if let Some(addrs) = doh_lookup(&doh, &name).await {
                    let it: reqwest::dns::Addrs = Box::new(addrs.into_iter());
                    return Ok(it);
                }
            }
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.collect();
            let it: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(it)
        })
    }
}
