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

use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use chrono::NaiveDateTime;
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
/// The checks live in the data plane (see [`crate::storage::Storage`]), so
/// every engine reads its own columns and hands them over **by name** (see
/// [`crate::row::Row`]) — the same way the events are read.
pub fn check_from_row(row: &dyn crate::row::Row) -> anyhow::Result<UptimeCheck> {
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
    /// **Only `http` is asked today** ⇒ ⇒ — but the kind is written down
    /// ⇒ ⇒, so the history says what was asked ⇒ ⇒ and a probe that arrives
    /// later has its place to sit in ⇒ ⇒.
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
    pub fn accepts(&self, http_code: u16, body: Option<&str>) -> bool {
        // **The upside-down monitor** ⇒ ⇒ — a down answer is its up answer
        // ⇒ ⇒ — is decided before anything else ⇒ ⇒.
        let normal = self.accepts_code(http_code) && self.accepts_body(body);
        if self.upside_down {
            !normal
        } else {
            normal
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
    fn accepts_body(&self, body: Option<&str>) -> bool {
        let Some(keyword) = self.keyword.as_ref().filter(|word| !word.is_empty()) else {
            return true;
        };
        let Some(body) = body else {
            // **No body** ⇒ ⇒ — and a keyword was asked for ⇒ ⇒ — the answer
            // cannot say up ⇒ ⇒.
            return false;
        };
        let has = body.contains(keyword.as_str());
        if self.invert_keyword {
            !has
        } else {
            has
        }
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
            } => format!("up — {http_code} in {latency_ms} ms"),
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
        let started = Instant::now();
        match self.request(url, rules) {
            Ok((http_code, body)) => {
                let latency = started.elapsed().as_millis() as u64;
                // The server answered. A 404 or a 500 still means it is there.
                if rules.accepts(http_code, body.as_deref()) {
                    Verdict::Up {
                        http_code,
                        latency_ms: latency,
                    }
                } else {
                    Verdict::Down {
                        error: format!("the server answered with {http_code}"),
                        // **The transport carried it** — the answer was a 500,
                        // not a failure of the way there.
                        transport_code: 0,
                    }
                }
            }
            Err(error) => {
                let (transport_code, _) = classify(&error);
                let message = error.to_string();
                // It did not answer. Is that the site, or us?
                let references = self.check_references();
                if references.is_empty() {
                    Verdict::Down {
                        error: message,
                        transport_code,
                    }
                } else {
                    Verdict::NetworkDown {
                        error: message,
                        transport_code,
                        references,
                    }
                }
            }
        }
    }

    /// The check as a record, ready to be stored.
    pub fn record(
        &self,
        target_id: &str,
        url: &str,
        org_id: &str,
        rules: &Rules,
    ) -> UptimeCheck {
        self.record_attempt(target_id, url, org_id, rules, 0, true)
    }

    /// **One round** — the tries of it, one row each.
    ///
    /// **The rows before the last one are pending** ⇒ ⇒ — the round has not
    /// answered yet ⇒ ⇒ — and the last one is the verdict ⇒ ⇒ (Kuma's rule:
    /// every retry is its own row ⇒ ⇒ and the ones before the last are
    /// PENDING ⇒ ⇒) ⇒ ⇒ ⇒.
    pub fn record_round(
        &self,
        target_id: &str,
        url: &str,
        org_id: &str,
        rules: &Rules,
        max_retries: i64,
        retry_interval_secs: i64,
    ) -> Vec<UptimeCheck> {
        let mut rows = Vec::new();
        let mut attempt: i64 = 0;
        loop {
            let last = attempt >= max_retries;
            let check = self.record_attempt(target_id, url, org_id, rules, attempt as i16, last);
            let down = check.status == STATUS_DOWN;
            rows.push(check);
            if last || !down || attempt >= max_retries {
                break;
            }
            attempt += 1;
            if retry_interval_secs > 0 {
                std::thread::sleep(std::time::Duration::from_secs(retry_interval_secs as u64));
            }
        }
        rows
    }

    /// **One try of the round** — the rows before the last one are pending.
    pub fn record_attempt(
        &self,
        target_id: &str,
        url: &str,
        org_id: &str,
        rules: &Rules,
        attempt_no: i16,
        is_final: bool,
    ) -> UptimeCheck {
        let at = crate::db::now();
        let started = Instant::now();
        let (status, http_code, transport_code, latency_ms, error, details, network_ok) =
            match self.request(url, rules) {
                Ok((http_code, body)) => {
                    let latency = started.elapsed().as_millis() as u64;
                    if rules.accepts(http_code, body.as_deref()) {
                        (
                            STATUS_UP,
                            Some(http_code),
                            Some(0),
                            Some(latency),
                            None,
                            None,
                            None,
                        )
                    } else {
                        (
                            STATUS_DOWN,
                            Some(http_code),
                            Some(0),
                            Some(latency),
                            Some(format!("the server answered with {http_code}")),
                            None,
                            None,
                        )
                    }
                }
                Err(error) => {
                    let (transport_code, _) = classify(&error);
                    let details = details_of(&error);
                    let references = self.check_references();
                    let network_ok = Some(references.is_empty());
                    let error = if references.is_empty() {
                        error.to_string()
                    } else {
                        format!(
                            "{error} (our own network failed too: {})",
                            references.join("; ")
                        )
                    };
                    (
                        // **The references answered** ⇒ ⇒ — so it is the
                        // site's fault ⇒ ⇒ and it is down ⇒ ⇒; **they did
                        // not** ⇒ ⇒ — then we cannot tell ⇒ ⇒.
                        if references.is_empty() {
                            STATUS_DOWN
                        } else {
                            STATUS_UNKNOWN
                        },
                        None,
                        Some(transport_code),
                        None,
                        Some(error),
                        details,
                        network_ok,
                    )
                }
            };

        UptimeCheck {
            org_id: org_id.to_string(),
            target_id: target_id.to_string(),
            url: Some(url.to_string()),
            monitor_type: "http".to_string(),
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

    /// Ask a URL for its page.
    fn request(&self, url: &str, rules: &Rules) -> Result<(u16, Option<String>), ureq::Error> {
        let agent = ureq::Agent::config_builder()
            .timeout_global(Some(self.timeout))
            .build()
            .new_agent();

        // **The body is only read when a rule asks for it** — a keyword or a
        // JSON path ⇒ ⇒ — because a body is expensive and nobody asked for it
        // ⇒ ⇒.
        if rules.wants_the_body() {
            match agent.get(url).call() {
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

        match agent.head(url).call() {
            Ok(response) => Ok((response.status().as_u16(), None)),
            // A status code is still an answer: the server is there.
            Err(ureq::Error::StatusCode(code)) => Ok((code, None)),
            Err(err) => Err(err),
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
                use std::net::ToSocketAddrs;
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
            } else if check.network_ok == Some(false) {
                unknown.push(address);
            } else {
                down.push(address);
            }
        }

        let state = if !down.is_empty() {
            "down"
        } else if !unknown.is_empty() {
            "unknown"
        } else if up.is_empty() {
            "none"
        } else {
            "up"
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
    /// Work it out from the checks.
    pub fn of(checks: &[UptimeCheck]) -> Availability {
        let total = checks.len();
        let unknown = checks.iter().filter(|check| check.network_ok == Some(false)).count();
        let answered: Vec<&UptimeCheck> = checks.iter().filter(|check| check.is_up()).collect();
        let up = answered.len();
        let counted = total - unknown;
        let percent = if counted == 0 {
            0.0
        } else {
            (up as f64 / counted as f64) * 100.0
        };
        let average_latency_ms = if answered.is_empty() {
            None
        } else {
            let sum: u64 = answered.iter().filter_map(|check| check.latency_ms).sum();
            Some(sum / answered.len() as u64)
        };

        Availability {
            checks: total,
            up,
            // **Two decimals** ⇒ ⇒ (Kuma's rule ⇒ ⇒ — a month with one bad
            // minute is 99.988% ⇒ ⇒, and one decimal would say 100.0% ⇒ ⇒
            // which is a lie ⇒ ⇒) ⇒ ⇒.
            percent: (percent * 100.0).round() / 100.0,
            unknown,
            average_latency_ms,
        }
    }
}
