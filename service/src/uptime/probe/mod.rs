//! The probes: how a target is asked, and what counts as an answer.
//!
//! **One file per kind of monitor** ⇒ ⇒ (a probe that arrives later has its
//! own place to sit in ⇒ ⇒ — and none of them brings a dependency with it ⇒
//! ⇒ (they are std's sockets and the HTTP client we already have ⇒ ⇒) ⇒
//! ⇒.
//!
//! **The kind of monitor decides the probe** (Kuma's rule, mneme#409) ⇒ ⇒ —
//! and every probe says the same thing ⇒ ⇒, so the fact table does not change
//! when a kind of monitor arrives ⇒ ⇒.

mod dns;
mod http;
mod tcp;

pub use dns::Dns;
pub use http::Http;
pub use tcp::Tcp;

use std::time::Duration;

use super::{Rules, Settings};

/// **What one probe found.**
#[derive(Debug, Clone)]
pub struct Observation {
    /// The status of the answer — one of the five values.
    pub status: i16,
    /// The HTTP status code, when the probe spoke HTTP.
    pub http_code: Option<u16>,
    /// Which stage the transport failed at (`0` when it carried it).
    pub transport_code: Option<i16>,
    /// How long it took, in milliseconds.
    pub latency_ms: Option<u64>,
    /// What went wrong.
    pub error: Option<String>,
    /// The structured details.
    pub details: Option<String>,
}

impl Observation {
    /// **An answer that counts as up.**
    pub fn up(latency_ms: u64, http_code: Option<u16>) -> Self {
        Observation {
            status: super::STATUS_UP,
            http_code,
            transport_code: Some(0),
            latency_ms: Some(latency_ms),
            error: None,
            details: None,
        }
    }

    /// **An answer that counts as down.**
    pub fn down(
        latency_ms: u64,
        transport_code: i16,
        error: String,
        details: Option<String>,
    ) -> Self {
        Observation {
            status: super::STATUS_DOWN,
            http_code: None,
            transport_code: Some(transport_code),
            latency_ms: Some(latency_ms),
            error: Some(error),
            details,
        }
    }

    /// **An answer we cannot give** — the probe for this kind of monitor is
    /// not here yet, so nothing can be said about the target.
    pub fn cannot_tell(kind: &str) -> Self {
        Observation {
            status: super::STATUS_UNKNOWN,
            http_code: None,
            transport_code: None,
            latency_ms: None,
            error: Some(format!("the probe for {kind} is not here yet")),
            details: None,
        }
    }
}

/// **A probe asks one thing and says what it found.**
pub trait Probe: Send + Sync {
    /// The kind of monitor this probe is for.
    fn kind(&self) -> &'static str;

    /// Ask the address, and say what was found.
    fn ask(
        &self,
        address: &str,
        rules: &Rules,
        settings: &Settings,
        timeout: Duration,
    ) -> Observation;
}

/// **The HTTP probe.**
static HTTP: Http = Http;
/// **The TCP probe.**
static TCP: Tcp = Tcp;
/// **The DNS probe.**
static DNS: Dns = Dns;

/// **The probe of a kind of monitor** — `None` when we do not have it yet.
///
/// The kinds that are HTTP with a rule on top of it (`keyword` ·
/// `json_query`) are the HTTP probe: the rule is what tells them apart, and
/// it is already judged.
pub fn probe_for(kind: &str) -> Option<&'static dyn Probe> {
    match kind {
        "http" | "https" | "keyword" | "json_query" | "json-query" => Some(&HTTP),
        "tcp" | "port" => Some(&TCP),
        "dns" => Some(&DNS),
        _ => None,
    }
}

/// **The kinds of monitor we can really ask** — what the page may offer.
pub fn probe_kinds() -> Vec<&'static str> {
    vec!["http", "tcp", "dns"]
}

/// **The address as the probe of this kind wants it.**
///
/// An HTTP monitor is given a scheme when it has none (that is what a reader
/// types); a TCP or a DNS monitor is given the address as it is — a port and
/// a host are not a URL.
pub fn address_for(kind: &str, address: &str) -> String {
    let trimmed = address.trim();
    match kind {
        "tcp" | "port" | "dns" => trimmed.to_string(),
        _ => {
            if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
                trimmed.to_string()
            } else if trimmed.is_empty() {
                String::new()
            } else {
                format!("https://{trimmed}")
            }
        }
    }
}

/// **The host and the port of an address** — "host:port", or a URL's own.
pub fn host_and_port(address: &str) -> Option<(String, u16)> {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return None;
    }
    let Some((scheme, rest)) = trimmed.split_once("://") else {
        return split_host_port(trimmed, 0);
    };
    let rest = rest.split('/').next().unwrap_or(rest);
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => 0,
    };
    split_host_port(rest, default_port)
}

/// **The host of an address** — with the scheme and the path taken off.
pub fn host_of(address: &str) -> String {
    let trimmed = address.trim();
    let rest = match trimmed.split_once("://") {
        Some((_, rest)) => rest,
        None => trimmed,
    };
    let rest = rest.split('/').next().unwrap_or(rest);
    // A port is not part of the name.
    match rest.rsplit_once(':') {
        Some((host, port)) if port.parse::<u16>().is_ok() => host.to_string(),
        _ => rest.to_string(),
    }
}

/// **A host and a port out of one piece of text.**
fn split_host_port(text: &str, default_port: u16) -> Option<(String, u16)> {
    if let Some((host, port)) = text.rsplit_once(':') {
        if let Ok(port) = port.parse::<u16>() {
            if !host.is_empty() && port > 0 {
                return Some((host.trim_matches(['[', ']']).to_string(), port));
            }
        }
    }
    if default_port > 0 && !text.is_empty() {
        return Some((text.to_string(), default_port));
    }
    None
}
