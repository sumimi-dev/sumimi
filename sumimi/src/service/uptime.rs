//! Uptime: is the website actually answering?
//!
//! Analytics tells you how much traffic arrived. It cannot tell you whether
//! the site was **down** — a site that is down gets no traffic, which looks
//! exactly like a site nobody wants.
//!
//! So the service checks the websites it knows about and keeps the answers.
//!
//! # The one thing that makes it useful: ruling out **our** network
//!
//! A failed check means one of two things: the site is down, or **we** cannot
//! reach the internet. Those need different reactions, so the checker does not
//! guess:
//!
//! when the check fails, it also checks two references —
//!
//! | reference | what it rules out |
//! | --- | --- |
//! | `https://www.bing.com/` | the DNS and the HTTP path |
//! | `8.8.8.8:53` (a TCP connect) | the network itself, with no name lookup involved |
//!
//! * the references answer → **the site is down**;
//! * they do not → **we are offline** — and the check says so instead of
//!   blaming the site.
//!
//! A check that succeeded needs no references: the site answered, so the
//! network was fine.

mod probe;

pub use probe::{
    address_for, host_and_port, host_of, probe_for, probe_kinds, Observation, Probe,
};

use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate, NaiveDateTime};
use serde::{Deserialize, Serialize};

/// One check of one website.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UptimeCheck {
    /// **The org the check belongs to** — the tenant.
    ///
    /// **The checks live in the org's folder** ⇒ ⇒ — so the write has to know
    /// which org it is ⇒ ⇒ ⇒.
    pub org_id: String,
    /// The target that was checked — **a server, not a website.**
    ///
    /// **The uptime is its own kind of thing** ⇒ ⇒ ⇒ (what is watched is a
    /// host ⇒ ⇒ ⇒ — a website is only one thing that can be watched ⇒ ⇒ ⇒)
    /// ⇒ ⇒ ⇒.
    pub target_id: String,
    /// **The address that was asked** — the target's own, or one of its
    /// endpoints (the health check, the login page, the API).
    ///
    /// It is what lets the page say **which** address is down, instead of
    /// only that one of them is (Kuma's rule for a parent).
    pub url: Option<String>,
    /// **What kind of probe asked** — `http` today.
    ///
    /// The others are the shapes Uptime Kuma has (`tcp` · `dns` · `ping` ·
    /// `keyword` · `json_query` · `push` · …) ⇒ ⇒ **the column is open now,
    /// so the table does not have to be altered the day one of them arrives**
    /// ⇒ ⇒ ⇒.
    pub monitor_type: String,
    /// When the check happened.
    pub at: NaiveDateTime,
    /// **The status of the check** — one of the five values (see
    /// [`STATUS_UP`] and its neighbours).
    pub status: i16,
    /// The HTTP status code, if the server answered at all.
    ///
    /// **It is the HTTP code, and it says so** — the uptime is HTTP for the
    /// ninety per cent, and a column that says what it is does not have to be
    /// renamed the day another kind of check arrives.
    pub http_code: Option<u16>,
    /// **Which stage the transport failed at** — `0` when the request went
    /// out and an answer came back.
    ///
    /// | code | stage |
    /// |---:|---|
    /// | 0 | the transport carried it |
    /// | 1 | the name did not resolve |
    /// | 2 | the connection was refused |
    /// | 3 | the TLS handshake failed |
    /// | 4 | the answer did not come in time |
    /// | 5 | the connection broke |
    /// | 6 | the request could not be sent |
    /// | 7 | the answer could not be read |
    /// | 8 | the network was not there |
    /// | 9 | the server did not speak what we asked for |
    /// | 10 | **we** are the ones who are broken (a bad url, a bad certificate, a bug of ours) |
    /// | 11 | a transport fault that does not have a name yet |
    ///
    /// **The codes are by stage, not by how bad it is** ⇒ ⇒ 1 → 9 is the
    /// order of the pipeline (the name, then the connection, then the
    /// handshake, then the answer) ⇒ ⇒ ⇒.
    pub transport_code: Option<i16>,
    /// How long it took, in milliseconds.
    pub latency_ms: Option<u64>,
    /// **Which attempt of the round** — `0` is the first try.
    ///
    /// A round that retries writes one row per try ⇒ ⇒ and this says which
    /// try a row is ⇒ ⇒ (Kuma's heartbeats carry a `retries` count ⇒ ⇒ —
    /// ours can be counted from the rows ⇒ ⇒) ⇒ ⇒ ⇒.
    pub attempt_no: i16,
    /// **Is this the last attempt of the round?**
    pub is_final: bool,
    /// What went wrong, if something did.
    pub error: Option<String>,
    /// **The structured details** — a JSON document.
    ///
    /// `{"error_kind":"ConnectionRefused","error_code":61}` — the name the
    /// failure is known by and the operating system's own number for it
    /// (`ECONNREFUSED` is 61 on macOS and 111 on Linux: the number is the
    /// same fact, the name is not).
    pub details: Option<String>,
    /// Was the network itself fine?
    ///
    /// `None` when the check succeeded — the question did not arise.
    /// `Some(false)` when the references failed too: **we** are offline, and
    /// the site is not to blame.
    pub network_ok: Option<bool>,
}

impl UptimeCheck {
    /// **Did it answer?** — the status says so.
    pub fn is_up(&self) -> bool {
        self.status == STATUS_UP
    }

    /// **A check with nothing known yet** — the target, the address and the
    /// moment. Everything else the checker fills in.
    ///
    /// The codes are empty until they are known, and one try is one round
    /// until the retry ladder arrives.
    pub fn new(target_id: &str, url: Option<String>, at: NaiveDateTime, org_id: &str) -> Self {
        UptimeCheck {
            org_id: org_id.to_string(),
            target_id: target_id.to_string(),
            url,
            monitor_type: "http".to_string(),
            at,
            status: STATUS_DOWN,
            http_code: None,
            transport_code: None,
            latency_ms: None,
            attempt_no: 0,
            is_final: true,
            error: None,
            details: None,
            network_ok: None,
        }
    }
}

/// **A check, read out of a row** — the same in every engine.
///
/// The checks live in the data plane (see [`crate::service::storage::Storage`]), so
/// every engine reads its own columns and hands them over **by name** (see
/// [`crate::service::row::Row`]) — the same way the events are read.
pub fn check_from_row(row: &dyn crate::service::row::Row) -> anyhow::Result<UptimeCheck> {
    Ok(UptimeCheck {
        // **The org is not a column** ⇒ ⇒ — the checks live in the org's
        // file ⇒ ⇒ and the file says which org it is ⇒ ⇒ ⇒.
        org_id: String::new(),
        target_id: row.text("target_id")?.unwrap_or_default(),
        url: row.text("url")?,
        monitor_type: row
            .text("monitor_type")?
            .unwrap_or_else(|| "http".to_string()),
        at: row
            .time("checked_at")?
            .ok_or_else(|| anyhow::anyhow!("the check has no moment"))?,
        // **The status** ⇒ ⇒ — the column of the new shape ⇒ ⇒; a shard
        // from before the change carries the yes or no instead ⇒ ⇒, and that
        // one is read as up or down ⇒ ⇒ ⇒.
        status: match row.int("status") {
            Ok(Some(value)) => value as i16,
            _ => match row.bool("ok") {
                Ok(Some(true)) => STATUS_UP,
                Ok(Some(false)) => STATUS_DOWN,
                _ => STATUS_UNKNOWN,
            },
        },
        http_code: row.int("http_code")?.map(|code| code as u16),
        transport_code: row.int("transport_code")?.map(|code| code as i16),

        latency_ms: row.int("latency_ms")?.map(|latency| latency as u64),
        attempt_no: row.int("attempt_no")?.unwrap_or(0) as i16,
        is_final: row.bool("is_final")?.unwrap_or(true),
        error: row.text("error")?,
        details: row.text("details")?,
        network_ok: row.bool("network_ok")?,
    })
}

/// Something that is watched — **a server.**
///
/// The uptime is its own kind of thing ⇒ ⇒ ⇒: what is watched is a host ⇒
/// ⇒ ⇒ (an address that answers ⇒ ⇒ ⇒), and a website is only one of the
/// things that can be watched ⇒ ⇒ ⇒.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UptimeTarget {
    /// The id of the target.
    pub id: String,
    /// The name a reader knows it by.
    pub name: String,
    /// The address that is asked.
    pub url: String,
    /// When it was added.
    pub created_at: NaiveDateTime,
    /// **The org the target belongs to** — the tenant.
    ///
    /// **The checks live in the org's folder** ⇒ ⇒ — the target's history is
    /// the org's data ⇒ ⇒ ⇒.
    pub org_id: String,
    /// **The kind of monitor** — Kuma's word for it: `http`, `tcp`, `ping`, …
    ///
    /// **The kind decides the probe** — see [`probe_for`] — and the history
    /// says what was asked ⇒ ⇒.
    #[serde(default)]
    pub monitor_type: String,
    /// **How often it is asked** — Kuma's `interval`, in seconds.
    ///
    /// **Zero means the instance's own interval** ⇒ ⇒ — the one every target
    /// had before the targets could say otherwise ⇒ ⇒.
    #[serde(default)]
    pub interval_secs: i64,
    /// **How long one attempt may take** — Kuma's `timeout`, in seconds.
    ///
    /// **Zero means the interval times 0.8** ⇒ ⇒ — Kuma's own rule ⇒ ⇒.
    #[serde(default)]
    pub timeout_secs: i64,
    /// **How many times one round tries again** — Kuma's `maxretries`.
    #[serde(default)]
    pub max_retries: i64,
    /// **How long between two tries** — Kuma's `retryInterval`, in seconds.
    #[serde(default)]
    pub retry_interval_secs: i64,
    /// **What counts as up** — the rules, as one JSON object.
    ///
    /// **Kuma's knobs, in one place**: `accepted_statuscodes`, `keyword`,
    /// `invert_keyword`, `json_path`, `json_path_operator`,
    /// `expected_value`, `upside_down` ⇒ ⇒ — see [`Rules`] ⇒ ⇒.
    ///
    /// **Empty means the instance's own rule** ⇒ ⇒ — "under 500 is up" ⇒ ⇒.
    #[serde(default)]
    pub rules: String,
    /// **The tags it carries** — one JSON array of names.
    ///
    /// **They are the groups a reader filters by** ⇒ ⇒ — Kuma's tags ⇒ ⇒.
    #[serde(default)]
    pub tags: String,
    /// **The group it belongs to** — empty when it belongs to none.
    ///
    /// **The tree** ⇒ ⇒ (a target that holds other targets ⇒ ⇒ — its state
    /// is the worst of theirs ⇒ ⇒) ⇒ ⇒. Kuma's column is `parent` ⇒ ⇒;
    /// ours says what it is ⇒ ⇒.
    #[serde(default)]
    pub parent_id: String,
    /// **What the monitor says about itself** — a line the reader sees.
    #[serde(default)]
    pub description: String,
    /// **Where it sits in the list** — the smaller, the earlier (Kuma's
    /// weight).
    #[serde(default)]
    pub weight: i64,
    /// **The kind's own settings** — one JSON text (the method and the body
    /// of an HTTP monitor, the record type of a DNS one).
    #[serde(default)]
    pub settings: String,
}

/// **What counts as up** — the rules of one monitor.
///
/// **Kuma's knobs, the same names** ⇒ ⇒ — so a Kuma monitor comes across with
/// its rules intact ⇒ ⇒.
///
/// | the knob | what it says |
/// |---|---|
/// | `accepted_statuscodes` | the codes that are up — `200-299`, `200`, … |
/// | `keyword` | a word the body must carry |
/// | `invert_keyword` | the word must **not** be there |
/// | `json_path` | a path into the body's JSON |
/// | `json_path_operator` | how the value is compared — `>`, `<`, `==`, … |
/// | `expected_value` | what the value must be |
/// | `upside_down` | a down answer means up |
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rules {
    /// The codes that are up — `200-299`, `200`, …
    #[serde(default)]
    pub accepted_statuscodes: Option<String>,
    /// A word the body must carry.
    #[serde(default)]
    pub keyword: Option<String>,
    /// The word must **not** be there.
    #[serde(default)]
    pub invert_keyword: bool,
    /// A path into the body's JSON.
    #[serde(default)]
    pub json_path: Option<String>,
    /// How the value is compared — `>`, `<`, `==`, …
    #[serde(default)]
    pub json_path_operator: Option<String>,
    /// What the value must be.
    #[serde(default)]
    pub expected_value: Option<String>,
    /// A down answer means up.
    #[serde(default)]
    pub upside_down: bool,
}

impl Rules {
    /// **Does a rule want the body?** — a keyword or a JSON path does.
    pub fn wants_the_body(&self) -> bool {
        self.keyword.as_ref().map(|word| !word.is_empty()).unwrap_or(false)
            || self.json_path.as_ref().map(|path| !path.is_empty()).unwrap_or(false)
    }

    /// **The rules of a target** — its own, or the instance's.
    ///
    /// **A target that says nothing gets the instance's rule** ⇒ ⇒ — "under
    /// 500 is up" ⇒ ⇒ — the one every monitor had before the rules existed
    /// ⇒ ⇒.
    pub fn of(target: &UptimeTarget) -> Rules {
        let rules: Rules = serde_json::from_str(&target.rules).unwrap_or_default();
        rules
    }

    /// **Is this answer up?** — the code, and the body.
    ///
    /// **The rules are Kuma's** ⇒ ⇒: the accepted codes decide first ⇒ ⇒ —
    /// and a body with a keyword in it (or without one, when the keyword is
    /// inverted) decides second ⇒ ⇒.
    ///
    /// **`Err` is a rule we cannot judge** — the body is not JSON, or the
    /// path is not one we can read, or the operator is one we do not know.
    /// That is not the site being down: it is us not being able to say, and
    /// it is said out loud rather than quietly ignored.
    pub fn accepts(&self, http_code: u16, body: Option<&str>) -> Result<bool, String> {
        // **The upside-down monitor** ⇒ ⇒ — a down answer is its up answer
        // ⇒ ⇒ — is decided before anything else ⇒ ⇒.
        let normal = self.accepts_code(http_code) && self.accepts_body(body)?;
        if self.upside_down {
            Ok(!normal)
        } else {
            Ok(normal)
        }
    }

    /// **Does the code say up?**
    fn accepts_code(&self, http_code: u16) -> bool {
        let Some(codes) = self.accepted_statuscodes.as_ref() else {
            // **No codes given** ⇒ ⇒ — the instance's rule ⇒ ⇒.
            return http_code < 500;
        };
        codes
            .split(',')
            .map(|part| part.trim())
            .filter(|part| !part.is_empty())
            .any(|part| match part.split_once('-') {
                Some((from, to)) => {
                    let from: u16 = from.trim().parse().unwrap_or(0);
                    let to: u16 = to.trim().parse().unwrap_or(from);
                    (from..=to).contains(&http_code)
                }
                None => part.parse::<u16>().map(|code| code == http_code).unwrap_or(false),
            })
    }

    /// **Does the body say up?**
    fn accepts_body(&self, body: Option<&str>) -> Result<bool, String> {
        // **The keyword** — a word the body must carry (or must not).
        if let Some(keyword) = self.keyword.as_ref().filter(|word| !word.is_empty()) {
            let Some(body) = body else {
                // **No body** ⇒ ⇒ — and a keyword was asked for ⇒ ⇒ — the answer
                // cannot say up ⇒ ⇒.
                return Ok(false);
            };
            let has = body.contains(keyword.as_str());
            let carries = if self.invert_keyword { !has } else { has };
            if !carries {
                return Ok(false);
            }
        }

        // **The JSON path** — the value at the path, compared with the
        // expected one. This is Kuma's `jsonPath` knob, and it was read but
        // never judged (the knob did nothing).
        self.accepts_json(body)
    }

    /// **Does the JSON path say up?**
    fn accepts_json(&self, body: Option<&str>) -> Result<bool, String> {
        let Some(path) = self.json_path.as_ref().filter(|path| !path.is_empty()) else {
            return Ok(true);
        };
        let Some(body) = body else {
            // **No body** and a path was asked for — the answer cannot say up.
            return Ok(false);
        };
        let document: serde_json::Value = serde_json::from_str(body)
            .map_err(|error| format!("the body is not JSON: {error}"))?;
        let Some(value) = crate::service::jsonpath::lookup(&document, path) else {
            // **The path is not in the body** — the rule is not satisfied.
            return Ok(false);
        };
        let expected = self.expected_value.as_deref().unwrap_or("");
        let operator = self.json_path_operator.as_deref().unwrap_or("==");
        crate::service::jsonpath::compare(value, operator, expected)
    }
}

/// **How much of a body is kept** — 512 bytes, the cap the design says.
const BODY_LIMIT: usize = 512;

/// **The status of a check** — the five values, the way Kuma has four.
///
/// | the value | the name | when |
/// |---:|---|---|
/// | 0 | down | it did not answer, and we can say it is not our fault |
/// | 1 | up | it answered |
/// | 2 | pending | an earlier try of the round — not the verdict |
/// | 3 | maintenance | a maintenance window covers it |
/// | 4 | unknown | **we cannot tell** — our network is down, or our probe is |
///
/// **The numbers are Kuma's** ⇒ ⇒ (down 0, up 1, pending 2, maintenance 3
/// ⇒ ⇒) ⇒ ⇒ — and the fifth is ours ⇒ ⇒ (Kuma has no such state ⇒ ⇒ — we
/// are finer ⇒ ⇒, and Kuma's shape comes out of ours ⇒ ⇒) ⇒ ⇒ ⇒.
pub const STATUS_DOWN: i16 = 0;
pub const STATUS_UP: i16 = 1;
pub const STATUS_PENDING: i16 = 2;
pub const STATUS_MAINTENANCE: i16 = 3;
pub const STATUS_UNKNOWN: i16 = 4;

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The website answered.
    Up {
        /// The HTTP status code.
        http_code: u16,
        /// How long it took, in milliseconds.
        latency_ms: u64,
    },
    /// The website did not answer, and the network is fine — **the site is
    /// down**.
    Down {
        /// What went wrong.
        error: String,
        /// Which stage of the transport it failed at.
        transport_code: i16,
    },
    /// The website did not answer, and neither did the references — **we are
    /// offline**, so nothing can be said about the site.
    NetworkDown {
        /// What went wrong with the website.
        error: String,
        /// Which stage of the transport it failed at.
        transport_code: i16,
        /// What went wrong with the references.
        references: Vec<String>,
    },
    /// **Nothing can be said** — the probe for this kind of monitor is not
    /// here yet, so the target was not asked at all.
    Unknown {
        /// What is missing.
        error: String,
    },
}

impl Verdict {
    /// Is the website up?
    pub fn is_up(&self) -> bool {
        matches!(self, Verdict::Up { .. })
    }

    /// The one-line summary.
    pub fn summary(&self) -> String {
        match self {
            Verdict::Up {
                http_code,
                latency_ms,
            } => {
                // **A probe that does not speak HTTP has no code** — the port
                // was open, or the name resolved.
                if *http_code == 0 {
                    format!("up — {latency_ms} ms")
                } else {
                    format!("up — {http_code} in {latency_ms} ms")
                }
            }
            Verdict::Down {
                error,
                transport_code,
            } => format!("down — {error} (stage {transport_code})"),
            Verdict::NetworkDown {
                error,
                transport_code,
                references,
            } => format!(
                "cannot tell — {error} (stage {transport_code}; and our own network failed: {})",
                references.join("; ")
            ),
            Verdict::Unknown { error } => format!("cannot tell — {error}"),
        }
    }
}

/// **Which stage of the transport the failure happened at, and what it is
/// called.**
///
/// **The codes are the owner's** (the design, #404): 0 the request went out
/// and an answer came back · 1 the name did not resolve · 2 the connection
/// was refused · 3 the handshake failed · 4 the answer did not come in time ·
/// 5 the connection broke · 6 the request could not be sent · 7 the answer
/// could not be read · 8 the network was not there · 9 the server did not
/// speak what we asked for · 10 **we** are the ones who are broken · 11 a
/// fault that does not have a name yet.
///
/// **The codes are by stage, not by how bad it is** ⇒ ⇒ 1 → 9 is the order
/// of the pipeline ⇒ ⇒ ⇒.
fn classify(err: &ureq::Error) -> (i16, String) {
    match err {
        // **The name did not resolve.**
        ureq::Error::HostNotFound => (1, "HostNotFound".to_string()),
        // **The connection was refused.**
        ureq::Error::ConnectionFailed => (2, "ConnectionFailed".to_string()),
        // **The handshake failed.**
        ureq::Error::Tls(_) => (3, "Tls".to_string()),
        ureq::Error::Rustls(_) => (3, "Rustls".to_string()),
        ureq::Error::Pem(_) => (3, "Pem".to_string()),
        ureq::Error::TlsRequired => (3, "TlsRequired".to_string()),
        // **The answer did not come in time** — a name that did not come is
        // still a name that did not come.
        ureq::Error::Timeout(timeout) => (timeout_code(timeout), "Timeout".to_string()),
        // **The proxy was not there.**
        ureq::Error::InvalidProxyUrl => (8, "InvalidProxyUrl".to_string()),
        ureq::Error::ConnectProxyFailed(_) => (8, "ConnectProxyFailed".to_string()),
        // **The request could not be sent.**
        ureq::Error::BodyExceedsLimit(_) => (6, "BodyExceedsLimit".to_string()),
        // **The server did not speak what we asked for.**
        ureq::Error::Protocol(_) => (9, "Protocol".to_string()),
        ureq::Error::TooManyRedirects => (9, "TooManyRedirects".to_string()),
        ureq::Error::RedirectFailed => (9, "RedirectFailed".to_string()),
        // **The answer could not be read.**
        ureq::Error::BodyStalled => (7, "BodyStalled".to_string()),
        // **We are the ones who are broken.**
        ureq::Error::BadUri(_) => (10, "BadUri".to_string()),
        ureq::Error::Http(_) => (10, "Http".to_string()),
        ureq::Error::RequireHttpsOnly(_) => (10, "RequireHttpsOnly".to_string()),
        ureq::Error::LargeResponseHeader(_, _) => (10, "LargeResponseHeader".to_string()),
        // **The network said something we do not have a name for.**
        ureq::Error::Io(io) => (io_code(io.kind()), format!("{:?}", io.kind())),
        _ => (11, "Other".to_string()),
    }
}

/// **Which stage a timeout belongs to** — a name that did not come is a name
/// that did not come, and a connection that did not come is a connection.
fn timeout_code(timeout: &ureq::Timeout) -> i16 {
    match timeout {
        ureq::Timeout::Resolve => 1,
        ureq::Timeout::Connect => 2,
        _ => 4,
    }
}

/// **Which stage an operating system's error belongs to**.
fn io_code(kind: std::io::ErrorKind) -> i16 {
    use std::io::ErrorKind::*;
    match kind {
        NotFound => 1,
        ConnectionRefused => 2,
        TimedOut => 4,
        ConnectionReset | ConnectionAborted => 5,
        BrokenPipe => 6,
        UnexpectedEof => 7,
        NetworkUnreachable | HostUnreachable => 8,
        PermissionDenied => 10,
        _ => 11,
    }
}

/// **The details of a failure** — a JSON document.
///
/// The name the failure is known by, and the operating system's own number
/// for it (`ECONNREFUSED` is 61 on macOS and 111 on Linux: the number is the
/// same fact, the name is not).
fn details_of(err: &ureq::Error) -> Option<String> {
    let (code, kind) = classify(err);
    let mut document = serde_json::Map::new();
    document.insert("error_kind".to_string(), serde_json::json!(kind));
    document.insert("transport_code".to_string(), serde_json::json!(code));
    if let ureq::Error::Io(io) = err {
        if let Some(number) = io.raw_os_error() {
            document.insert("error_code".to_string(), serde_json::json!(number));
        }
    }
    Some(serde_json::Value::Object(document).to_string())
}

/// **An incident** — a run of down, and the up that ended it.
///
/// **It is derived, not stored** (Kuma's rule): the checks are the truth, and
/// an incident is a shape they have.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Incident {
    /// When it started.
    pub from: NaiveDateTime,
    /// When it ended — the up that closed it. `None` when it is still going.
    pub to: Option<NaiveDateTime>,
    /// How many checks it took.
    pub checks: usize,
    /// How long it lasted, in seconds.
    pub duration_secs: i64,
}

impl Incident {
    /// **Is it still going?**
    pub fn is_open(&self) -> bool {
        self.to.is_none()
    }
}

/// **The incidents in a set of checks** — a run of down, and the up that
/// ended it.
///
/// **Only the verdicts count** — a pending row is a try, and a row we could
/// not read says nothing about the site.
pub fn incidents_of(checks: &[UptimeCheck]) -> Vec<Incident> {
    let mut verdicts: Vec<&UptimeCheck> = checks
        .iter()
        .filter(|check| check.is_final && check.status != STATUS_PENDING)
        .collect();
    verdicts.sort_by_key(|check| check.at);

    let mut incidents: Vec<Incident> = Vec::new();
    for check in verdicts {
        match check.status {
            STATUS_DOWN => {
                // **A down opens one** — and a down inside one is part of it.
                if let Some(open) = incidents.last_mut().filter(|incident| incident.is_open()) {
                    open.checks += 1;
                    continue;
                }
                incidents.push(Incident {
                    from: check.at,
                    to: None,
                    checks: 1,
                    duration_secs: 0,
                });
            }
            STATUS_UP => {
                // **An up closes the open one.**
                if let Some(open) = incidents.last_mut().filter(|incident| incident.is_open()) {
                    open.to = Some(check.at);
                    open.duration_secs = (open.to.unwrap() - open.from).num_seconds();
                }
            }
            _ => {
                // **We could not say** — that is not the site being up, so
                // the incident stays open.
            }
        }
    }
    incidents
}

/// **The kind of a target that holds other targets** — a group.
///
/// **It is not watched** ⇒ ⇒ — it has no address of its own ⇒ ⇒ — and its
/// state is the worst of its children's ⇒ ⇒ (Kuma's rule ⇒ ⇒).
pub const GROUP: &str = "group";

/// **Is this target a group?**
pub fn is_group(target: &UptimeTarget) -> bool {
    target.monitor_type.trim().eq_ignore_ascii_case(GROUP)
}

/// **The state of a group** — the worst of its children (Kuma's rule).
///
/// **Down beats unknown beats up** ⇒ ⇒ — and a group with no children is
/// "none" ⇒ ⇒ (not "up": nothing was watched ⇒ ⇒).
pub fn group_state(children: &[String]) -> String {
    let mut worst = "up".to_string();
    let mut any = false;
    for child in children {
        any = true;
        worst = match (worst.as_str(), child.as_str()) {
            ("down", _) | (_, "down") => "down".to_string(),
            ("unknown", _) | (_, "unknown") => "unknown".to_string(),
            ("none", _) | (_, "none") => "none".to_string(),
            _ => "up".to_string(),
        };
    }
    if !any {
        return "none".to_string();
    }
    worst
}

/// **One event** — a change of state, with the reason (Kuma's "important
/// beat": a change down, or a change back up).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    /// The target it happened to.
    pub target_id: String,
    /// The state at that moment.
    pub status: i16,
    /// When it happened.
    pub at: NaiveDateTime,
    /// What went wrong (when something did).
    pub message: Option<String>,
}

/// **The events of a set of checks** — the changes, not every beat.
///
/// **Only the changes count** (Kuma's rule): a down and the up that ended it
/// are two events, and the beats in between are not.
pub fn events_of(checks: &[UptimeCheck]) -> Vec<Event> {
    let mut ordered: Vec<&UptimeCheck> = checks.iter().collect();
    ordered.sort_by_key(|check| check.at);

    let mut events = Vec::new();
    let mut previous: Option<i16> = None;
    for check in ordered {
        if !check.is_final || check.status == STATUS_PENDING {
            continue;
        }
        let changed = match previous {
            // **The first beat is an event** (Kuma's rule) — the reader wants
            // to see when the monitoring started.
            None => true,
            Some(previous) => previous != check.status && check.status != STATUS_UNKNOWN,
        };
        if changed {
            events.push(Event {
                target_id: check.target_id.clone(),
                status: check.status,
                at: check.at,
                message: check.error.clone(),
            });
        }
        previous = Some(check.status);
    }
    events
}

/// **The kind's own settings** — what a monitor of this kind needs beyond
/// its address.
///
/// **One JSON text on the target** ⇒ ⇒ (the knobs of the kind live with the
/// target ⇒ ⇒) ⇒ ⇒.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    /// **The method** — `GET` unless the monitor says otherwise.
    #[serde(default)]
    pub method: Option<String>,
    /// **The body** — what is sent with a `POST` (or a `PUT`).
    #[serde(default)]
    pub body: Option<String>,
    /// **The headers** — one per line, `Name: Value`.
    #[serde(default)]
    pub headers: Option<String>,
    /// **How many redirects to follow** — ten unless the monitor says
    /// otherwise.
    #[serde(default)]
    pub max_redirects: Option<i64>,
    /// **Ignore the certificate** — for a monitor of a host with a private
    /// certificate.
    #[serde(default)]
    pub ignore_tls: Option<bool>,
    /// **The record a DNS monitor wants** — `A` unless it says otherwise.
    #[serde(default)]
    pub dns_type: Option<String>,
    /// **The resolver a DNS monitor asks** — `1.1.1.1` unless it says
    /// otherwise.
    #[serde(default)]
    pub dns_server: Option<String>,
}

impl Settings {
    /// **The settings of a target** — out of its own text.
    pub fn of(target: &UptimeTarget) -> Settings {
        serde_json::from_str(&target.settings).unwrap_or_default()
    }

    /// **The method** — `GET` unless the monitor says otherwise.
    pub fn method(&self) -> String {
        match self.method.as_deref().map(str::trim).map(str::to_uppercase) {
            Some(method) if !method.is_empty() => method,
            _ => String::from("GET"),
        }
    }

    /// **The headers** — one pair per line.
    pub fn headers(&self) -> Vec<(String, String)> {
        let Some(text) = self.headers.as_deref() else {
            return Vec::new();
        };
        text.lines()
            .filter_map(|line| {
                let line = line.trim();
                if line.is_empty() {
                    return None;
                }
                let (name, value) = line.split_once(':')?;
                let name = name.trim();
                if name.is_empty() {
                    return None;
                }
                Some((name.to_string(), value.trim().to_string()))
            })
            .collect()
    }
}

/// **The status page** — the outside's answer, and its own settings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UptimeStatusPage {
    /// Its own name.
    #[serde(default)]
    pub id: String,
    /// **The address it is at** — `/status/<slug>`.
    #[serde(default)]
    pub slug: String,
    /// **What the reader sees as the title.**
    #[serde(default)]
    pub title: String,
    /// **A line about it.**
    #[serde(default)]
    pub description: String,
    /// **Is it public?** — the outside's answer is not the admin's.
    #[serde(default = "yes")]
    pub published: bool,
}

/// **The strategies a maintenance window can have** (Kuma's six).
///
/// | the strategy | when it is open |
/// |---|---|
/// | `single` | between the two dates |
/// | `manual` | while it is switched on |
/// | `cron` | on the cron's turns, for the duration |
/// | `recurring-interval` | every N days, between the times |
/// | `recurring-weekday` | on the weekdays, between the times |
/// | `recurring-day-of-month` | on the days of the month, between the times |
pub const STRATEGIES: [&str; 6] = [
    "single",
    "manual",
    "cron",
    "recurring-interval",
    "recurring-weekday",
    "recurring-day-of-month",
];

/// **A maintenance window** — when a target is not judged.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UptimeMaintenance {
    /// Its own name — empty means it is made new.
    #[serde(default)]
    pub id: String,
    /// What the reader calls it.
    pub title: String,
    /// A line about it.
    #[serde(default)]
    pub description: String,
    /// **Is it switched on?**
    #[serde(default = "yes")]
    pub active: bool,
    /// **When it is open** — one of [`STRATEGIES`].
    #[serde(default)]
    pub strategy: String,
    /// **The day it starts** (the `single` strategy).
    #[serde(default)]
    pub start_date: Option<NaiveDate>,
    /// **The day it ends** (the `single` strategy).
    #[serde(default)]
    pub end_date: Option<NaiveDate>,
    /// **The time of the day it starts** — "22:30".
    #[serde(default)]
    pub start_time: String,
    /// **The time of the day it ends** — "02:00".
    #[serde(default)]
    pub end_time: String,
    /// **The weekdays** — "mon", "tue" (the `recurring-weekday` strategy).
    #[serde(default)]
    pub weekdays: Vec<String>,
    /// **The days of the month** — 1 to 31 (the `recurring-day-of-month`
    /// strategy).
    #[serde(default)]
    pub days_of_month: Vec<i64>,
    /// **Every N days** (the `recurring-interval` strategy).
    #[serde(default = "one")]
    pub interval_day: i64,
    /// **The cron's turns** — five fields (the `cron` strategy).
    #[serde(default)]
    pub cron: String,
    /// **The timezone the times are in.**
    #[serde(default)]
    pub timezone: String,
    /// **How long one turn lasts** — in minutes (the `cron` strategy).
    #[serde(default)]
    pub duration: i64,
    /// When it was made.
    #[serde(default)]
    pub created_at: NaiveDateTime,
    /// **The targets it covers.**
    #[serde(default)]
    pub targets: Vec<String>,
}

/// **Yes, by default.**
fn yes() -> bool {
    true
}

/// **One, by default.**
fn one() -> i64 {
    1
}

impl UptimeMaintenance {
    /// **Is the window open at this moment?** — the strategy decides.
    pub fn covers(&self, now: NaiveDateTime) -> bool {
        if !self.active {
            return false;
        }
        match self.strategy.as_str() {
            "manual" => true,
            "single" => self.covers_once(now),
            "cron" => self.covers_by_cron(now),
            "recurring-interval" => self.covers_every_n_days(now),
            "recurring-weekday" => self.covers_on_weekdays(now),
            "recurring-day-of-month" => self.covers_on_days_of_month(now),
            _ => false,
        }
    }

    /// **Between the two dates** — the one that happens once.
    fn covers_once(&self, now: NaiveDateTime) -> bool {
        let day = now.date();
        let after = self.start_date.map(|start| day >= start).unwrap_or(true);
        let before = self.end_date.map(|end| day <= end).unwrap_or(true);
        after && before
    }

    /// **On the cron's turns** — for the duration.
    fn covers_by_cron(&self, now: NaiveDateTime) -> bool {
        if self.cron.trim().is_empty() {
            return false;
        }
        let minutes = self.duration.max(0);
        // **The turn before now** — the window opens then and lasts.
        for back in 0..=minutes.max(1) {
            let moment = now - chrono::Duration::minutes(back);
            if cron_matches(&self.cron, moment) {
                return true;
            }
        }
        false
    }

    /// **Every N days** — between the times.
    fn covers_every_n_days(&self, now: NaiveDateTime) -> bool {
        let Some(start) = self.start_date else {
            return false;
        };
        let days = (now.date() - start).num_days();
        if days < 0 || days % self.interval_day.max(1) != 0 {
            return false;
        }
        self.within_the_times(now)
    }

    /// **On the weekdays** — between the times.
    fn covers_on_weekdays(&self, now: NaiveDateTime) -> bool {
        if !self.weekday_of(now) {
            return false;
        }
        self.within_the_times(now)
    }

    /// **On the days of the month** — between the times.
    fn covers_on_days_of_month(&self, now: NaiveDateTime) -> bool {
        let day = now.date().day() as i64;
        if !self.days_of_month.contains(&day) {
            return false;
        }
        self.within_the_times(now)
    }

    /// **Is today one of the weekdays?**
    fn weekday_of(&self, now: NaiveDateTime) -> bool {
        let today = now.weekday().num_days_from_monday() as i64;
        self.weekdays.iter().any(|day| {
            let day = day.trim().to_lowercase();
            let number = match day.as_str() {
                "mon" | "monday" => 0,
                "tue" | "tuesday" => 1,
                "wed" | "wednesday" => 2,
                "thu" | "thursday" => 3,
                "fri" | "friday" => 4,
                "sat" | "saturday" => 5,
                "sun" | "sunday" => 6,
                _ => return false,
            };
            number == today
        })
    }

    /// **Is the moment between the two times of the day?**
    fn within_the_times(&self, now: NaiveDateTime) -> bool {
        let (Some(start), Some(end)) = (minutes_of_day(&self.start_time), minutes_of_day(&self.end_time))
        else {
            // **No times** — the whole day.
            return true;
        };
        let now = now.time();
        if start <= end {
            now >= start && now <= end
        } else {
            // **Across midnight** — the window is the evening and the night.
            now >= start || now <= end
        }
    }
}

/// **The minutes of the day** — "22:30" is 1350.
fn minutes_of_day(text: &str) -> Option<chrono::NaiveTime> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let (hour, minute) = text.split_once(':')?;
    let hour: u32 = hour.trim().parse().ok()?;
    let minute: u32 = minute.trim().parse().ok()?;
    if hour > 23 || minute > 59 {
        return None;
    }
    chrono::NaiveTime::from_hms_opt(hour, minute, 0)
}

/// **Does the cron's turn fall on this moment?** — five fields.
fn cron_matches(cron: &str, moment: NaiveDateTime) -> bool {
    let fields: Vec<&str> = cron.split_whitespace().collect();
    if fields.len() != 5 {
        return false;
    }
    let minute = moment.format("%M").to_string().parse::<u32>().unwrap_or(0);
    let hour = moment.format("%H").to_string().parse::<u32>().unwrap_or(0);
    let day = moment.format("%d").to_string().parse::<u32>().unwrap_or(0);
    let month = moment.format("%m").to_string().parse::<u32>().unwrap_or(0);
    let weekday = moment.weekday().num_days_from_monday() + 1;
    cron_field_matches(fields[0], minute)
        && cron_field_matches(fields[1], hour)
        && cron_field_matches(fields[2], day)
        && cron_field_matches(fields[3], month)
        && cron_field_matches(fields[4], weekday)
}

/// **Does one field of a cron match the value?** — `*` · `5` · `2-6` · `*/3` ·
/// `2-6/2`.
fn cron_field_matches(field: &str, value: u32) -> bool {
    let field = field.trim();
    if field.is_empty() || field == "*" {
        return true;
    }
    for part in field.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.trim().parse::<u32>().unwrap_or(1).max(1)),
            None => (part, 1),
        };
        let (from, to) = if range.trim() == "*" {
            (0, u32::MAX)
        } else if let Some((from, to)) = range.split_once('-') {
            match (from.trim().parse::<u32>(), to.trim().parse::<u32>()) {
                (Ok(from), Ok(to)) => (from, to),
                _ => continue,
            }
        } else {
            match range.trim().parse::<u32>() {
                Ok(one) => (one, one),
                Err(_) => continue,
            }
        };
        if value >= from && value <= to && (value - from) % step == 0 {
            return true;
        }
    }
    false
}

/// **What the monitor does about itself** — paused, and the windows in which
/// it is not to be judged.
///
/// It lives in the same JSON text as the rules (that column is one text), but
/// it is a different thing: **the rules say what counts as up, this says
/// whether we ask at all.**
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Control {
    /// **Paused** — the monitor is not asked.
    #[serde(default)]
    pub paused: Option<bool>,
}

impl Control {
    /// **The control of a target** — it is read out of the same text as the
    /// rules.
    pub fn of(target: &UptimeTarget) -> Control {
        serde_json::from_str(&target.rules).unwrap_or_default()
    }

    /// **Is the monitor to be judged at this moment?** — `None` when it is,
    /// and the reason when it is not.
    ///
    /// **A paused monitor and a monitor under a window are not failures** —
    /// they are not judged, so the status is maintenance (Kuma's third
    /// state).
    pub fn blocks(&self, _at: NaiveDateTime) -> Option<String> {
        if self.paused.unwrap_or(false) {
            return Some("the monitor is paused".to_string());
        }
        None
    }

}

/// **How long one attempt may take** — the target's own timeout, or the
/// instance's when the monitor does not say.
///
/// **The target's timeout is Kuma's `timeout`** — it was stored and never
/// used, so every monitor was asked with the instance's.
pub fn timeout_of(target: &UptimeTarget, instance_timeout: Duration) -> Duration {
    if target.timeout_secs > 0 {
        Duration::from_secs(target.timeout_secs as u64)
    } else {
        instance_timeout
    }
}

/// **What one check needs** — the target, the address, the rules and the kind.
///
/// It is one struct because a check takes all of it, and a list of arguments
/// is a list that can be forgotten to be filled in.
#[derive(Debug, Clone)]
pub struct UptimeAsk {
    /// The target that is checked.
    pub target_id: String,
    /// The address that is asked.
    pub url: String,
    /// The org the check belongs to.
    pub org_id: String,
    /// What counts as up.
    pub rules: Rules,
    /// **What the monitor does about itself** — paused, and the windows in
    /// which it is not judged.
    pub control: Control,
    /// **The kind of monitor** — it decides the probe.
    pub kind: String,
    /// **The kind's own settings** — the method and the body of an HTTP
    /// monitor, and so on.
    pub settings: Settings,
    /// **The window that covers it** — when there is one, the target is not
    /// judged at all.
    pub maintenance: Option<String>,
    /// How many times one round tries again.
    pub max_retries: i64,
    /// How long between two tries.
    pub retry_interval_secs: i64,
}

/// The checker: it asks a website whether it is there.
#[derive(Debug, Clone)]
pub struct Checker {
    /// How long to wait for an answer.
    pub timeout: Duration,
    /// The references that rule out our own network.
    pub references: Vec<String>,
    /// The address that is connected to directly (no name lookup).
    pub reference_address: String,
}

impl Default for Checker {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            // The two the issue asks for.
            references: vec!["https://www.bing.com/".to_string()],
            reference_address: "8.8.8.8:53".to_string(),
        }
    }
}

impl Checker {
    /// A checker with a given timeout.
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            timeout,
            ..Self::default()
        }
    }
    /// Check a URL.
    ///
    /// This is a **blocking** call: it is made from a thread that is allowed to
    /// block (`spawn_blocking`), never from the request path.
    pub fn check(&self, url: &str, rules: &Rules) -> Verdict {
        self.check_kind("http", url, rules)
    }

    /// **Check an address with the probe its kind names** — and the kind's
    /// own settings (the method and the body of an HTTP monitor).
    pub fn check_kind_with(
        &self,
        kind: &str,
        address: &str,
        rules: &Rules,
        settings: &Settings,
    ) -> Verdict {
        self.check_with(kind, address, rules, settings)
    }

    /// **Check an address with the probe its kind of monitor names.**
    ///
    /// The kind decides the probe (Kuma's rule), so a target that was
    /// migrated from Kuma as a port is asked over TCP, and one that was
    /// migrated as a database is not asked over HTTP.
    pub fn check_kind(&self, kind: &str, address: &str, rules: &Rules) -> Verdict {
        self.check_with(kind, address, rules, &Settings::default())
    }

    /// **The check itself** — the probe, the rules and the kind's own
    /// settings.
    fn check_with(
        &self,
        kind: &str,
        address: &str,
        rules: &Rules,
        settings: &Settings,
    ) -> Verdict {
        let started = Instant::now();
        let Some(probe) = probe_for(kind) else {
            return Verdict::Unknown {
                error: Observation::cannot_tell(kind).error.unwrap_or_default(),
            };
        };
        let observation = probe.ask(address, rules, settings, self.timeout);
        match observation.status {
            STATUS_UP => Verdict::Up {
                http_code: observation.http_code.unwrap_or(0),
                latency_ms: observation
                    .latency_ms
                    .unwrap_or_else(|| started.elapsed().as_millis() as u64),
            },
            STATUS_DOWN => {
                let error = observation.error.unwrap_or_default();
                let transport_code = observation.transport_code.unwrap_or(0);
                // **Is the failure ours?** — the references answer too.
                let references = self.check_references();
                if references.is_empty() {
                    Verdict::Down {
                        error,
                        transport_code,
                    }
                } else {
                    Verdict::NetworkDown {
                        error,
                        transport_code,
                        references,
                    }
                }
            }
            _ => Verdict::Unknown {
                error: observation.error.unwrap_or_default(),
            },
        }
    }

    /// The check as a record, ready to be stored.
    pub fn record(&self, ask: &UptimeAsk) -> UptimeCheck {
        self.record_attempt(ask, 0, true)
    }

    /// **One round** — the tries of it, one row each.
    ///
    /// **The rows before the last one are pending** ⇒ ⇒ — the round has not
    /// answered yet ⇒ ⇒ — and the last one is the verdict ⇒ ⇒ (Kuma's rule:
    /// every retry is its own row ⇒ ⇒ and the ones before the last are
    /// PENDING ⇒ ⇒) ⇒ ⇒ ⇒.
    pub fn record_round(&self, ask: &UptimeAsk) -> Vec<UptimeCheck> {
        let mut rows = Vec::new();
        let mut attempt: i64 = 0;
        loop {
            let last = attempt >= ask.max_retries;
            let check = self.record_attempt(ask, attempt as i16, last);
            let down = check.status == STATUS_DOWN;
            rows.push(check);
            if last || !down || attempt >= ask.max_retries {
                break;
            }
            attempt += 1;
            if ask.retry_interval_secs > 0 {
                std::thread::sleep(std::time::Duration::from_secs(ask.retry_interval_secs as u64));
            }
        }
        rows
    }

    /// **One try of the round** — the rows before the last one are pending.
    pub fn record_attempt(
        &self,
        ask: &UptimeAsk,
        attempt_no: i16,
        is_final: bool,
    ) -> UptimeCheck {
        let UptimeAsk {
            target_id,
            url,
            org_id,
            rules,
            control,
            kind,
            settings,
            maintenance,
            ..
        } = ask;
        let at = crate::service::db::now();

        // **A window over it** — then it is not judged at all, and the status
        // is maintenance: not a failure, and not an answer either.
        if let Some(reason) = maintenance.clone() {
            return UptimeCheck {
                org_id: org_id.to_string(),
                target_id: target_id.to_string(),
                url: Some(url.to_string()),
                monitor_type: kind.to_string(),
                at,
                status: STATUS_MAINTENANCE,
                http_code: None,
                transport_code: None,
                latency_ms: None,
                attempt_no,
                is_final,
                error: Some(reason),
                details: None,
                network_ok: None,
            };
        }

        // **Is the monitor paused?** — the same, and it is its own switch.
        if let Some(reason) = control.blocks(at) {
            return UptimeCheck {
                org_id: org_id.to_string(),
                target_id: target_id.to_string(),
                url: Some(url.to_string()),
                monitor_type: kind.to_string(),
                at,
                status: if is_final { STATUS_MAINTENANCE } else { STATUS_PENDING },
                http_code: None,
                transport_code: None,
                latency_ms: None,
                attempt_no,
                is_final,
                error: Some(reason),
                details: None,
                network_ok: None,
            };
        }

        let (status, http_code, transport_code, latency_ms, error, details, network_ok) =
            match probe_for(kind) {
                None => (
                    // **The probe for this kind is not here yet** — the target
                    // was not asked, so nothing can be said about it.
                    STATUS_UNKNOWN,
                    None,
                    None,
                    None,
                    Some(format!("the probe for {kind} is not here yet")),
                    None,
                    None,
                ),
                Some(probe) => {
                    let observation = probe.ask(url, rules, settings, self.timeout);
                    if observation.status == STATUS_UP {
                        (
                            STATUS_UP,
                            observation.http_code,
                            observation.transport_code,
                            observation.latency_ms,
                            None,
                            None,
                            None,
                        )
                    } else if observation.status == STATUS_DOWN {
                        // **Is the failure ours?** — the references answer too.
                        let references = self.check_references();
                        let network_ok = Some(references.is_empty());
                        let error = match observation.error {
                            Some(error) if references.is_empty() => error,
                            Some(error) => format!(
                                "{error} (our own network failed too: {})",
                                references.join("; ")
                            ),
                            None => String::new(),
                        };
                        (
                            // **The references answered** — so it is the
                            // site's fault and it is down; **they did not** —
                            // then we cannot tell.
                            if references.is_empty() {
                                STATUS_DOWN
                            } else {
                                STATUS_UNKNOWN
                            },
                            observation.http_code,
                            observation.transport_code,
                            observation.latency_ms,
                            Some(error),
                            observation.details,
                            network_ok,
                        )
                    } else {
                        (
                            STATUS_UNKNOWN,
                            observation.http_code,
                            observation.transport_code,
                            observation.latency_ms,
                            observation.error,
                            observation.details,
                            None,
                        )
                    }
                }
            };

        UptimeCheck {
            org_id: org_id.to_string(),
            target_id: target_id.to_string(),
            url: Some(url.to_string()),
            monitor_type: kind.to_string(),
            at,
            // **A try that is not the last one is pending** ⇒ ⇒ — the round
            // has not answered yet ⇒ ⇒.
            status: if is_final { status } else { STATUS_PENDING },
            http_code,
            transport_code,
            latency_ms,
            // **Which try of the round** ⇒ ⇒ — and whether it is the last one
            // ⇒ ⇒ (the one that is the verdict ⇒ ⇒).
            attempt_no,
            is_final,
            error,
            details,
            network_ok,
        }
    }

    /// Check the references. An empty list means "the network is fine".
    fn check_references(&self) -> Vec<String> {
        let mut failures = Vec::new();

        // A plain TCP connection: no name lookup, so it isolates the network.
        if let Some(address) = self
            .reference_address
            .parse::<SocketAddr>()
            .ok()
            .or_else(|| {
                self.reference_address.to_socket_addrs().ok().and_then(|mut a| a.next())
            }) {
            if TcpStream::connect_timeout(&address, self.timeout).is_err() {
                failures.push(format!("{} is unreachable", self.reference_address));
            }
        } else {
            failures.push(format!("{} could not be looked up", self.reference_address));
        }

        // And one that needs the whole path: DNS and HTTP.
        for reference in &self.references {
            let agent = ureq::Agent::config_builder()
                .timeout_global(Some(self.timeout))
                .build()
                .new_agent();
            match agent.head(reference).call() {
                Ok(_) => {}
                Err(ureq::Error::StatusCode(_)) => {}
                Err(err) => failures.push(format!("{reference}: {err}")),
            }
        }

        failures
    }
}

/// **Ask a URL for its page** — the HTTP probe's way of asking.
fn request(
    url: &str,
    rules: &Rules,
    settings: &Settings,
    timeout: Duration,
) -> Result<(u16, Option<String>), ureq::Error> {
    let agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .build()
        .new_agent();

    // **The body is only read when a rule asks for it** — a keyword or a
    // JSON path ⇒ ⇒ — because a body is expensive and nobody asked for it
    // ⇒ ⇒.
    // **The method** — the monitor's own.
    let method = settings.method();
    let body = settings.body.as_deref().unwrap_or_default();
    let wants_the_body = rules.wants_the_body() || !body.is_empty();
    let headers = settings.headers();
    let payload = body.as_bytes().to_vec();

    // **The call** — the method, the headers, and the body if there is one.
    let result = match method.as_str() {
        "HEAD" => add_headers(agent.head(url), &headers).call(),
        "POST" => add_headers(agent.post(url), &headers).send(payload),
        "PUT" => add_headers(agent.put(url), &headers).send(payload),
        "PATCH" => add_headers(agent.patch(url), &headers).send(payload),
        "DELETE" => add_headers(agent.delete(url), &headers).call(),
        "OPTIONS" => add_headers(agent.options(url), &headers).call(),
        _ => add_headers(agent.get(url), &headers).call(),
    };

    if wants_the_body {
        match result {
            Ok(response) => {
                let code = response.status().as_u16();
                let body = response
                    .into_body()
                    .read_to_string()
                    .unwrap_or_default();
                return Ok((code, Some(body.chars().take(BODY_LIMIT).collect())));
            }
            Err(ureq::Error::StatusCode(code)) => return Ok((code, Some(String::new()))),
            Err(err) => return Err(err),
        }
    }

    match result {
        Ok(response) => Ok((response.status().as_u16(), None)),
        // A status code is still an answer: the server is there.
        Err(ureq::Error::StatusCode(code)) => Ok((code, None)),
        Err(err) => Err(err),
    }
}

/// **The headers on a request** — one pair per line of the monitor's own.
fn add_headers<B>(
    mut request: ureq::RequestBuilder<B>,
    headers: &[(String, String)],
) -> ureq::RequestBuilder<B> {
    for (name, value) in headers {
        request = request.header(name, value);
    }
    request
}

/// The availability of a website over a set of checks.
///
/// The percentage is over the checks that could say something: a check that
/// failed because **we** were offline says nothing about the site, so it is
/// left out of the count (and counted separately).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Availability {
    /// How many checks there were.
    pub checks: usize,
    /// How many of them the website answered.
    pub up: usize,
    /// The percentage, from 0 to 100.
    pub percent: f64,
    /// How many checks could not say anything (we were offline).
    pub unknown: usize,
    /// How many checks were under a maintenance window (we were told not to
    /// judge them).
    pub maintenance: usize,
    /// The average latency of the checks that answered, in milliseconds.
    pub average_latency_ms: Option<u64>,
}

/// **The state of a watched server** — the worst of its addresses.
///
/// Kuma's rule for a parent: the parent's state is the worst of its children,
/// and it says which children are down. Ours: the same, over the addresses of
/// one target (the target's own url and its endpoints).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TargetState {
    /// `up` · `down` · `unknown` · `none`.
    pub state: String,
    /// The addresses that are down.
    pub down: Vec<String>,
    /// The addresses that could not say anything (we were offline).
    pub unknown: Vec<String>,
    /// The addresses that answered.
    pub up: Vec<String>,
    /// When the last check was (unix seconds).
    pub last_check: Option<i64>,
    /// **Whether the last check is recent enough to speak for now.**
    ///
    /// The tolerance is two intervals (Kuma's rule): a check that is a minute
    /// old speaks for now, a check that is an hour old does not.
    pub current: bool,
}

impl TargetState {
    /// Work it out from the checks of a target.
    ///
    /// **The latest check of each address** is the one that counts — the
    /// others are history.
    pub fn of(checks: &[UptimeCheck], interval_secs: u64) -> TargetState {
        let mut latest: Vec<&UptimeCheck> = Vec::new();
        for check in checks {
            // **A pending row is not a verdict** — it is a try of a round that
            // has not answered yet, so it says nothing about the address.
            if check.status == STATUS_PENDING {
                continue;
            }
            let key = check.url.clone().unwrap_or_default();
            match latest
                .iter()
                .find(|held| held.url.clone().unwrap_or_default() == key)
            {
                Some(held) if held.at >= check.at => {}
                Some(_) => {
                    let at = latest
                        .iter()
                        .position(|held| held.url.clone().unwrap_or_default() == key)
                        .unwrap();
                    latest[at] = check;
                }
                None => latest.push(check),
            }
        }

        let mut down = Vec::new();
        let mut unknown = Vec::new();
        let mut up = Vec::new();
        for check in &latest {
            let address = check.url.clone().unwrap_or_default();
            if check.is_up() {
                up.push(address);
            } else if check.status == STATUS_MAINTENANCE {
                // **A window is not a failure** — we were told not to judge
                // it, and it is not down either.
            } else if check.status == STATUS_UNKNOWN || check.network_ok == Some(false) {
                // **We cannot say it is down** — our own network was down, or
                // we have no probe for this kind of monitor.
                unknown.push(address);
            } else {
                down.push(address);
            }
        }

        let state = if !down.is_empty() {
            "down"
        } else if !unknown.is_empty() {
            "unknown"
        } else if !up.is_empty() {
            "up"
        } else if latest
            .iter()
            .any(|check| check.status == STATUS_MAINTENANCE)
        {
            "maintenance"
        } else {
            "none"
        };

        let last_check = checks.iter().map(|check| check.at.and_utc().timestamp()).max();
        // **The tolerance is two intervals** ⇒ ⇒ (Kuma's rule ⇒ ⇒) ⇒ ⇒.
        let current = match last_check {
            Some(at) => {
                let age = now_seconds().saturating_sub(at).max(0) as u64;
                age <= interval_secs.saturating_mul(2)
            }
            None => false,
        };

        TargetState {
            state: state.to_string(),
            down,
            unknown,
            up,
            last_check,
            current,
        }
    }
}

/// The current moment, in seconds.
fn now_seconds() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Availability {
    /// Work it out from the checks, **by the count** — for the callers that
    /// do not know a window.
    ///
    /// **Only the verdicts count** — the tries before the last one of a
    /// round are pending, and a pending row is not a verdict.
    pub fn of(checks: &[UptimeCheck]) -> Availability {
        let verdicts: Vec<&UptimeCheck> = checks.iter().filter(|check| check.is_final).collect();
        let total = verdicts.len();
        let unknown = verdicts
            .iter()
            .filter(|check| check.status == STATUS_UNKNOWN || check.network_ok == Some(false))
            .count();
        let up = verdicts.iter().filter(|check| check.is_up()).count();
        let maintenance = verdicts
            .iter()
            .filter(|check| check.status == STATUS_MAINTENANCE)
            .count();
        let counted = total - unknown - maintenance;
        let percent = if counted == 0 {
            0.0
        } else {
            (up as f64 / counted as f64) * 100.0
        };
        let average_latency_ms = {
            let latencies: Vec<u64> = verdicts
                .iter()
                .filter(|check| check.is_up())
                .filter_map(|check| check.latency_ms)
                .collect();
            if latencies.is_empty() {
                None
            } else {
                Some(latencies.iter().sum::<u64>() / latencies.len() as u64)
            }
        };
        Availability {
            checks: total,
            up,
            percent: (percent * 100.0).round() / 100.0,
            unknown,
            maintenance,
            average_latency_ms,
        }
    }

    /// Work it out from the checks — **by the time, not by the count**
    /// (Kuma's rule).
    ///
    /// **A beat lasts until the next one** ⇒ ⇒ — so a check that stuck for
    /// five minutes weighs five minutes ⇒ ⇒, and one that answered in a
    /// second weighs a second ⇒ ⇒. Counting the rows would say they are the
    /// same ⇒ ⇒.
    ///
    /// **A maintenance window counts as up** ⇒ ⇒ (Kuma's rule ⇒ ⇒ — we were
    /// told not to judge it ⇒ ⇒) ⇒ ⇒.
    pub fn over(checks: &[UptimeCheck], window: Option<(i64, i64)>) -> Availability {
        let mut ordered: Vec<&UptimeCheck> = checks.iter().collect();
        ordered.sort_by_key(|check| check.at);

        // **How long each beat lasted** — until the next one, and the last
        // one until the window's end.
        let mut up_time = 0i64;
        let mut judged = 0i64;
        let mut unknown = 0usize;
        let mut up = 0usize;
        let mut maintenance = 0usize;
        let mut checks_count = 0usize;

        for (index, check) in ordered.iter().enumerate() {
            if !check.is_final {
                continue;
            }
            let start = check.at.and_utc().timestamp();
            let end = ordered
                .get(index + 1)
                .map(|next| next.at.and_utc().timestamp())
                .or_else(|| window.map(|(_, end)| end))
                .unwrap_or(start);
            let span = (end - start).max(0);
            checks_count += 1;
            match check.status {
                STATUS_UP => {
                    up += 1;
                    up_time += span;
                    judged += span;
                }
                STATUS_MAINTENANCE => {
                    maintenance += 1;
                    // **A window is not a failure** — it counts as up.
                    up_time += span;
                    judged += span;
                }
                STATUS_DOWN => {
                    judged += span;
                }
                _ => {
                    // **What we could not say** — our own network was down, or
                    // we have no probe for this kind of monitor.
                    unknown += 1;
                }
            }
        }

        let total = checks_count;
        // **There is no time to weigh** — one beat, or beats with no length
        // between them (a monitor that was just added) ⇒ ⇒ — so the count
        // says it instead ⇒ ⇒.
        if judged <= 0 {
            return Availability::of(checks);
        }
        let percent = (up_time as f64 / judged as f64) * 100.0;
        let average_latency_ms = {
            let latencies: Vec<u64> = ordered
                .iter()
                .filter(|check| check.is_final && check.is_up())
                .filter_map(|check| check.latency_ms)
                .collect();
            if latencies.is_empty() {
                None
            } else {
                Some(latencies.iter().sum::<u64>() / latencies.len() as u64)
            }
        };

        Availability {
            checks: total,
            up,
            percent: (percent * 100.0).round() / 100.0,
            unknown,
            maintenance,
            average_latency_ms,
        }
    }

}
