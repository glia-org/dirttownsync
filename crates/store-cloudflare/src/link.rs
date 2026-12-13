//! Invite links for crew Workers: `dirttown-sync://join/cf/<workers.dev host>#<join code>`.
//! The join code sits after `#`, so it never reaches a web server when the link passes
//! through the join page.

use sha2::{Digest, Sha256};

pub const LINK_PREFIX: &str = "dirttown-sync://join/cf/";

pub fn invite_link(host: &str, join_code: &str) -> String {
    format!("{LINK_PREFIX}{host}#{join_code}")
}

/// Host and join code of an invite link, or `None` when it is not a crew Worker link.
pub fn parse_link(link: &str) -> Option<(String, String)> {
    let rest = link.trim().strip_prefix(LINK_PREFIX)?;
    let (host, code) = rest.split_once('#')?;
    let host = host.trim_end_matches('/');
    let host_ok = !host.is_empty()
        && host.len() <= 253
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
        && !host.starts_with('.')
        && !host.starts_with('-');
    let code_ok = !code.is_empty() && code.len() <= 64 && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (host_ok && code_ok).then(|| (host.to_ascii_lowercase(), code.to_string()))
}

/// `https://<host>`; plain http only for a Worker running on this PC (`wrangler dev`, tests).
pub fn base_url(host: &str) -> String {
    if host.starts_with("127.0.0.1") || host.starts_with("localhost") {
        format!("http://{host}")
    } else {
        format!("https://{host}")
    }
}

/// The crew's ID: the same on every member's PC, derived from the Worker's host.
pub fn crew_id(host: &str) -> String {
    let d = Sha256::digest(host.as_bytes());
    crockford(&d[..16])
}

pub fn crockford(bytes: &[u8]) -> String {
    const A: &[u8] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let (mut out, mut value, mut bits) = (String::new(), 0u32, 0u32);
    for &b in bytes {
        value = (value << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            out.push(A[((value >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
        value &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(A[((value << (5 - bits)) & 31) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_round_trips() {
        let l = invite_link("dts-crew-ab12cd34.diggers-x7k2p.workers.dev", "7K3M0QX2Z9V1B4C8N6P5R2T0WY");
        assert_eq!(l, "dirttown-sync://join/cf/dts-crew-ab12cd34.diggers-x7k2p.workers.dev#7K3M0QX2Z9V1B4C8N6P5R2T0WY");
        assert_eq!(
            parse_link(&format!("  {l}\n")),
            Some(("dts-crew-ab12cd34.diggers-x7k2p.workers.dev".into(), "7K3M0QX2Z9V1B4C8N6P5R2T0WY".into()))
        );
    }

    #[test]
    fn bad_links_are_refused() {
        for l in [
            "dirttown-sync://join/cf/host.workers.dev",
            "dirttown-sync://join/cf/#CODE",
            "dirttown-sync://join/cf/ho st#CODE",
            "dirttown-sync://join/cf/evil.com/path#CODE",
            "dirttown-sync://join/od/host#CODE",
            "https://host.workers.dev#CODE",
            "dirttown-sync://join/cf/host.workers.dev#co de",
        ] {
            assert_eq!(parse_link(l), None, "{l}");
        }
    }

    #[test]
    fn crew_id_is_26_crockford_chars_and_stable() {
        let a = crew_id("x.workers.dev");
        assert_eq!(a.len(), 26);
        assert_eq!(a, crew_id("x.workers.dev"));
        assert_ne!(a, crew_id("y.workers.dev"));
        assert_eq!(crockford(&[0xff; 5]), "ZZZZZZZZ");
        assert_eq!(base_url("127.0.0.1:8787"), "http://127.0.0.1:8787");
        assert_eq!(base_url("a.workers.dev"), "https://a.workers.dev");
    }
}
