//! Checks a crew Worker's health address through the app's HTTP client (DNS over HTTPS first).
//! Usage: cargo run -p dts-store-cloudflare --example health -- <host>
use dts_store_cloudflare::{Http, HttpRequest, ReqwestHttp};

#[tokio::main]
async fn main() {
    let host = std::env::args().nth(1).expect("host");
    let res = ReqwestHttp::new().send(HttpRequest::new("GET", format!("https://{host}/v1/health"))).await;
    match res {
        Ok(r) => println!("HTTP {} {}", r.status, String::from_utf8_lossy(&r.body)),
        Err(e) => println!("no answer: {e}"),
    }
}
