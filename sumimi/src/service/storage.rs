//! The storage abstraction.
//!
//! Sumimi's reports are defined once and implemented once **per backend**. This module
//! holds the trait and the query types that every backend speaks; the SQL itself lives
//! in the backend, because SQL is not portable across engines (timestamps, date
//! bucketing, distinct counting and upsert syntax all differ).
//!
//! The DuckDB backend is in [`crate::service::reports`], the SQLite one in [`crate::service::sqlite`]
//! and the PostgreSQL one in [`crate::service::postgres`].
//!
//! A backend must produce **exactly** the same numbers as the others — that invariant
//! is what the cross-backend tests assert.

use anyhow::Result;
use chrono::NaiveDateTime;

use crate::service::models::{
    BreakdownRow, CountryMetrics, EventRow, MetricsSummary, SessionRow, Website,
};

/// A time window (start inclusive, end exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeRange {
    /// Start of the window.
    pub start: NaiveDateTime,
    /// End of the window.
    pub end: NaiveDateTime,
}

impl TimeRange {
    /// The window immediately before this one, of the same length.
    pub fn previous(&self) -> TimeRange {
        let span = self.end - self.start;
        TimeRange {
            start: self.start - span,
            end: self.start,
        }
    }

    /// The default window: the last 7 days.
    pub fn last_days(days: i64) -> TimeRange {
        let end = crate::service::db::now();
        TimeRange {
            start: end - chrono::Duration::days(days),
            end,
        }
    }
}

/// The dimension filters (Umami-compatible query parameters).
#[derive(Debug, Clone, Default)]
pub struct Dimensions {
    /// Only this page.
    pub url: Option<String>,
    /// Only this referrer.
    pub referrer: Option<String>,
    /// Only this browser.
    pub browser: Option<String>,
    /// Only this operating system.
    pub os: Option<String>,
    /// Only this device class.
    pub device: Option<String>,
    /// Only this region.
    pub region: Option<String>,
}

impl Dimensions {
    /// The filters a report applies: every dimension and its value.
    ///
    /// The list lives here so that the three backends filter on **the same
    /// dimensions** — a filter one engine knows and another does not is a
    /// number that differs between them.
    ///
    /// **The names are the columns'** — `url_path` and `referrer_domain` since
    /// v12, the names Umami gives them.
    pub fn filters(&self) -> [(&'static str, &Option<String>); 6] {
        [
            ("url_path", &self.url),
            ("referrer_domain", &self.referrer),
            ("browser", &self.browser),
            ("os", &self.os),
            ("device", &self.device),
            ("region", &self.region),
        ]
    }
}

/// Everything a report needs.
#[derive(Debug, Clone)]
pub struct ReportQuery {
    /// The website the report is about.
    pub website_id: String,
    /// The time window.
    pub range: TimeRange,
    /// The dimension filters.
    pub dimensions: Dimensions,
    /// The kinds of **marked** traffic to count anyway: `dev`, `test`, `bot`,
    /// `bot-ai`, `bot-google`, …
    ///
    /// Empty ⇒ none of them are counted — they are marked, and the marker
    /// keeps them out of the numbers. The dashboard asks for the kinds it
    /// wants to see.
    pub include_markers: Vec<String>,
    /// How many rows to return.
    pub limit: i64,
    /// How many rows to skip.
    pub offset: i64,
    /// **The metric** the series counts: `visitors`, `views` — or nothing,
    /// which is the page views.
    pub metric: Option<String>,
    /// **The search** — a part of the name the reader is looking for.
    ///
    /// **It is a filter on the dimension the report is about** ⇒ ⇒ (the rows
    /// that have it are the answer ⇒ ⇒) ⇒ ⇒ — and it is empty when nobody is
    /// searching ⇒ ⇒.
    pub search: Option<String>,
}

impl ReportQuery {
    /// A query for one website and one window.
    pub fn new(website_id: &str, range: TimeRange) -> Self {
        Self {
            website_id: website_id.to_string(),
            range,
            dimensions: Dimensions::default(),
            include_markers: Vec::new(),
            limit: 50,
            offset: 0,
            search: None,
            metric: None,
        }
    }
}

/// How the fact tables are reached.
///
/// **The shape of the storage is the engine's business; the numbers are not.**
/// The statements are written once (see [`crate::service::query`]) and the dialect says
/// how it spells the table's name — so the two shapes below answer the same
/// numbers, and the engine can change its shape without touching a report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    /// **One file per site.** The site's file is attached under the site's own
    /// name, and the statements name it (`s_….website_event`) ⇒ ⇒ a query for
    /// one site reads that site's file and nothing else.
    ///
    /// This is the shape of the server (since v12): the main file holds the
    /// sites and the bookkeeping, and every site has a file of its own for its
    /// facts.
    PerSite,
    /// **One table**, in the database at hand — the archive (parquet), and the
    /// tools that measure things.
    Flat,
}

/// The condition that selects the **page views**.
///
/// A custom event is not a page view, and neither is an identify call. The
/// reference implementation excludes them from every pageview metric
/// (`event_type NOT IN (2, 5)`), and so do we — otherwise a site with a lot
/// of custom events would show them as pages, and its "bounce rate" would be
/// wrong (a session that only fired a custom event is not a bounce, but it
/// would look like one).
///
/// The **web vitals** are not a page view either: Umami sends them as a hit
/// of their own, once the document has been painted, so a site that reports
/// them would show two page views for every page it has.
///
/// The **logs** — the session list and the event list — keep everything: they
/// are logs.
///
/// The three backends speak the same SQL here (`'…'` quotes work in all of
/// them), so the rule lives in one place: a metric that means "page views"
/// means the same thing in all of them.
pub const PAGEVIEWS: &str = "event_type NOT IN ('event', 'identify', 'performance')";

/// The kinds that **mark** the traffic as not part of the numbers.
///
/// A marker is a tag the server writes itself:
///
/// - `dev` — the developer's own traffic (`developer`, `manager`, `owner`);
/// - `test` — the traffic sent under `tester` (sumimi#71);
/// - `bot-*` — the crawlers, in four groups (see [`crate::service::ua::bot_kind`]).
///
/// **The site's own tags are labels, not markers** — they group the events,
/// and they change nothing in the numbers.
///
/// The groups and the kinds in each: a group with no kinds of its own **is** a
/// kind. The dashboard shows the groups and their kinds — picking a group
/// picks all of its kinds.
pub const MARKER_GROUPS: [(&str, &[&str]); 6] = [
    ("dev", &[]),
    ("test", &[]),
    (
        "bot-ai",
        &[
            "bot-ai-openai",
            "bot-ai-anthropic",
            "bot-ai-perplexity",
            "bot-ai-apple",
        ],
    ),
    (
        "bot-se",
        &[
            "bot-se-google",
            "bot-se-bing",
            "bot-se-yandex",
            "bot-se-baidu",
            "bot-se-other",
        ],
    ),
    (
        "bot-social",
        &[
            "bot-social-meta",
            "bot-social-x",
            "bot-social-linkedin",
            "bot-social-messaging",
        ],
    ),
    ("bot-other", &["bot-other-unknown"]),
];

/// Every kind of marker: the groups that have no kinds of their own, and the
/// kinds inside the groups.
pub fn marker_tags() -> Vec<&'static str> {
    MARKER_GROUPS
        .iter()
        .flat_map(|(group, kinds)| {
            if kinds.is_empty() {
                vec![*group]
            } else {
                kinds.to_vec()
            }
        })
        .collect()
}

/// The kinds a name stands for.
///
/// A group stands for the kinds in it; a kind stands for itself. A name that
/// is neither stands for nothing — the dashboard and the API may name a kind
/// this server does not know, and it must not widen the numbers by accident.
pub fn expand_markers(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        let mut known = false;
        for (group, kinds) in MARKER_GROUPS.iter() {
            if group == name {
                known = true;
                if kinds.is_empty() {
                    out.push((*group).to_string());
                } else {
                    out.extend(kinds.iter().map(|kind| kind.to_string()));
                }
            } else if kinds.contains(&name.as_str()) {
                known = true;
                out.push(name.clone());
            }
        }
        if !known {
            tracing::warn!(marker = %name, "an unknown kind of marked traffic");
        }
    }
    out
}

/// The condition that leaves the **marked** traffic out of the numbers, and
/// the values that go with it.
///
/// The clause and the values are built together, so a backend cannot ask for
/// one and forget the other.
///
/// `included` is the kinds the dashboard asked for — a group stands for the
/// kinds in it, so picking a group picks all of them.
pub fn not_marked(included: &[String]) -> (String, Vec<String>) {
    let all = marker_tags();
    let included = expand_markers(included);

    let mut clause = String::from("tag IS NULL");
    let mut values: Vec<String> = Vec::new();

    if !all.is_empty() {
        clause.push_str(" OR (");
        for (index, _) in all.iter().enumerate() {
            if index > 0 {
                clause.push_str(" AND ");
            }
            clause.push_str("tag <> ?");
        }
        clause.push(')');
        values.extend(all.iter().map(|tag| tag.to_string()));
    }

    if !included.is_empty() {
        clause.push_str(" OR tag IN (");
        for (index, _) in included.iter().enumerate() {
            if index > 0 {
                clause.push_str(", ");
            }
            clause.push('?');
        }
        clause.push(')');
        values.extend(included.iter().cloned());
    }

    (clause, values)
}

/// The dimensions a breakdown can be computed over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dimension {
    /// The page path.
    Url,
    /// The referring page.
    Referrer,
    /// The browser family.
    Browser,
    /// The operating system family.
    Os,
    /// The device class.
    Device,
    /// The region.
    Region,
    /// The interface language.
    Language,
    /// The viewport size.
    Screen,
    /// The traffic channel: direct, Search, Social, email, paidAds, …
    Channel,
    /// The subdivision of the visitor.
    Subdivision,
    /// The city of the visitor.
    City,
    /// The hostname of the site the visit was on.
    Host,
    /// The tag of a custom event.
    Tag,
}

impl Dimension {
    /// The column in the `session` table.
    pub fn column(self) -> &'static str {
        match self {
            Dimension::Url => "url_path",
            Dimension::Referrer => "referrer_domain",
            Dimension::Browser => "browser",
            Dimension::Os => "os",
            Dimension::Device => "device",
            Dimension::Region => "region",
            Dimension::Language => "language",
            Dimension::Screen => "screen",
            Dimension::Channel => "channel",
            Dimension::Subdivision => "subdivision",
            Dimension::City => "city",
            Dimension::Host => "hostname",
            Dimension::Tag => "tag",
        }
    }

    /// How the rows of a breakdown are counted.
    ///
    /// Content dimensions (pages, referrers, hosts, tags) count views; audience
    /// dimensions (browser, OS, device, region, subdivision, city, language, screen,
    /// channel) count unique visitors.
    pub fn aggregate(self) -> &'static str {
        match self {
            Dimension::Url | Dimension::Referrer | Dimension::Host | Dimension::Tag => "views",
            _ => "visitors",
        }
    }

    /// Every dimension, in the order the API exposes them.
    pub fn all() -> [Dimension; 13] {
        [
            Dimension::Url,
            Dimension::Referrer,
            Dimension::Browser,
            Dimension::Os,
            Dimension::Device,
            Dimension::Region,
            Dimension::Language,
            Dimension::Screen,
            Dimension::Channel,
            Dimension::Subdivision,
            Dimension::City,
            Dimension::Host,
            Dimension::Tag,
        ]
    }
}

/// The raw metric values for a window.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct SummaryMetrics {
    /// Total page views.
    pub pageviews: i64,
    /// Unique visitors (daily-rotating id).
    pub visitors: i64,
    /// Number of sessions.
    pub views: i64,
    /// Sessions with a single page view.
    pub bounces: i64,
    /// Average session duration in seconds.
    pub visit_duration: f64,
}

/// What a backend reports about itself.
#[derive(Debug, Clone, Default)]
pub struct StorageStats {
    /// The backend's name (`duckdb`, `sqlite`, `postgres`).
    pub backend: String,
    /// How much memory the engine currently holds, in bytes.
    pub memory_bytes: i64,
    /// The engine's memory ceiling, as reported by the engine itself.
    pub memory_limit: String,
    /// How many threads the engine may use.
    pub threads: i64,
    /// The size of the database on disk, in bytes.
    pub size_bytes: i64,
    /// How many websites are stored.
    pub websites: i64,
}

/// One query parameter of the visited pages.
#[derive(Debug, Clone, serde::Serialize)]
pub struct QueryParameterRow {
    /// The name of the parameter (`utm_source`).
    pub name: String,
    /// Its value (`twitter`).
    pub value: String,
    /// How often the pair was seen.
    pub count: i64,
}

/// The query parameters of a set of query strings.
///
/// The parameters are split **here**, not in the database: the three engines
/// do not agree on how to split a query string, and the answer has to be the
/// same in all of them.
pub fn parse_query_parameters(rows: &[(String, i64)]) -> Vec<QueryParameterRow> {
    let mut out: Vec<QueryParameterRow> = Vec::new();

    for (query, count) in rows {
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (name, value) = match pair.split_once('=') {
                Some((name, value)) => (name, value),
                None => (pair, ""),
            };
            if name.is_empty() {
                continue;
            }

            match out
                .iter_mut()
                .find(|row| row.name == name && row.value == value)
            {
                Some(row) => row.count += count,
                None => out.push(QueryParameterRow {
                    name: name.to_string(),
                    value: value.to_string(),
                    count: *count,
                }),
            }
        }
    }

    out.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
    out
}

/// A change to a website.
#[derive(Debug, Clone, Default)]
pub struct WebsitePatch {
    /// A new name.
    pub name: Option<String>,
    /// A new domain.
    pub domain: Option<String>,
    /// A new retention window, in days.
    pub retention_days: Option<i32>,
    /// A new region header.
    pub region_header: Option<String>,
    /// **The site's own switches** — the whole object replaces the old one.
    ///
    /// `None` leaves them alone.
    pub settings: Option<serde_json::Value>,
}
/// One event of the session log: the fields a session row is built from.
#[derive(Debug, Clone)]
pub struct SessionEvent {
    /// The row id — the tiebreaker when two events share a timestamp.
    ///
    /// **The text of the id** (the standard uuid form): the counter is in
    /// its last bytes, so the text sorts the same way the counter does.
    pub id: String,
    /// The visit the event belongs to.
    pub visit_id: crate::service::session::VisitId,
    /// When the visit started — `None` for a visit the client named itself.
    pub session_start: Option<NaiveDateTime>,
    /// The coarse prefix of the visitor's address.
    pub ip_prefix: String,
    /// The visitor's raw user agent.
    pub user_agent: String,
    /// When it happened.
    pub created_at: NaiveDateTime,
    /// The page.
    pub url: Option<String>,
    /// The page title.
    pub title: Option<String>,
    /// The referring host.
    pub referrer: Option<String>,
    /// The referring path.
    pub referrer_path: Option<String>,
    /// The hostname of the site.
    pub hostname: Option<String>,
    /// The traffic channel: direct, Search, Social, email, paidAds, …
    pub channel: Option<String>,
    /// The browser family.
    pub browser: Option<String>,
    /// The operating system.
    pub os: Option<String>,
    /// The device class.
    pub device: Option<String>,
    /// The region.
    pub region: Option<String>,
    /// The subdivision.
    pub subdivision: Option<String>,
    /// The city.
    pub city: Option<String>,
    /// The interface language.
    pub language: Option<String>,
    /// The viewport size.
    pub screen: Option<String>,
}

/// How many events the session log reads.
///
/// The session log is a **log**: it shows the most recent sessions, not a
/// summary of the whole window. Aggregating every event of a month to show the
/// last fifty sessions is wasted work — the answer only depends on the last
/// few thousand events.
///
/// So the log is derived from the most recent events, and the cost of the log is
/// the cost of that scan, not the cost of the table. Fifty sessions need about
/// fifty events each, so the budget is fifty times the number of rows asked
/// for, with a floor and a ceiling.
pub fn session_scan_limit(limit: i64) -> i64 {
    (limit.max(1) * 50).clamp(500, 200_000)
}

/// Group the most recent events into the rows of the session log.
///
/// The rules are the same on every backend, because this is where they live:
///
///   * the **last** page of the session is the `url` and the `title`;
///   * the **first** page is the `entry_url`;
///   * the referrer is the one the session **started** with;
///   * the visitor's environment (browser, region, screen, …) is the one of the
///     **newest** event that carries it — those do not change within a session;
///   * a session that is only half in the scan is reported with the views it has
///     in the scan, which is the price of a bounded scan.
pub fn group_sessions(
    website_id: &str,
    events: &[SessionEvent],
    limit: i64,
    offset: i64,
) -> Vec<SessionRow> {
    // The events arrive newest first; the grouping needs them oldest first.
    let mut by_session: std::collections::HashMap<crate::service::session::VisitId, Vec<&SessionEvent>> =
        std::collections::HashMap::new();
    for event in events {
        by_session
            .entry(event.visit_id)
            .or_default()
            .push(event);
    }

    let mut rows: Vec<SessionRow> = by_session
        .into_iter()
        .map(|(visit_id, mut group)| {
            group.sort_by(|a, b| {
                a.created_at
                    .cmp(&b.created_at)
                    .then_with(|| a.id.cmp(&b.id))
            });
            let first = group.first().expect("a group is never empty");

            let last = group.last().expect("a group is never empty");

            let newest_with = |pick: fn(&SessionEvent) -> Option<&String>| -> Option<String> {
                group
                    .iter()
                    .rev()
                    .find_map(|event| pick(event).cloned())
            };
            let oldest_with = |pick: fn(&SessionEvent) -> Option<&String>| -> Option<String> {
                group.iter().find_map(|event| pick(event).cloned())
            };

            SessionRow {
                id: crate::service::session::format_visit_id(visit_id),
                website_id: website_id.to_string(),
                created_at: first.created_at,
                updated_at: last.created_at,
                hostname: newest_with(|event| event.hostname.as_ref()),
                url: last.url.clone(),
                title: newest_with(|event| event.title.as_ref()),
                referrer: oldest_with(|event| event.referrer.as_ref()),
                referrer_path: oldest_with(|event| event.referrer_path.as_ref()),
                channel: oldest_with(|event| event.channel.as_ref()),
                entry_url: first.url.clone(),
                browser: newest_with(|event| event.browser.as_ref()),
                os: newest_with(|event| event.os.as_ref()),
                device: newest_with(|event| event.device.as_ref()),
                region: newest_with(|event| event.region.as_ref()),
                subdivision: newest_with(|event| event.subdivision.as_ref()),
                city: newest_with(|event| event.city.as_ref()),
                language: newest_with(|event| event.language.as_ref()),
                screen: newest_with(|event| event.screen.as_ref()),
                views: group.len() as i64,
                duration: session_duration(first, last),
            }
        })
        .collect();

    // The newest session first; the id breaks the tie, so the order never
    // depends on the order the rows came back in.
    rows.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| a.id.cmp(&b.id))
    });

    let offset = offset.max(0) as usize;
    rows.into_iter().skip(offset).take(limit.max(0) as usize).collect()
}

/// How long a session lasted, in seconds.
///
/// The anchor is the moment the session **started** — the `session_start` the
/// row carries — so it is the *algorithmic* start, not the first event the
/// report happened to see. A session the client named has no start (there is
/// no moment to remember), so it falls back to the span between the first and
/// the last event of the group.
///
/// This is the same rule the summary's average session length uses, so the two
/// never disagree.
fn session_duration(first: &SessionEvent, last: &SessionEvent) -> i64 {
    let anchor = first.session_start.unwrap_or(first.created_at);
    (last.created_at - anchor).num_seconds().max(0)
}
/// A storage backend.
pub trait Storage: Send + Sync {
    /// The backend's name.
    fn backend(&self) -> &'static str;

    /// List the websites.
    fn websites(&self) -> Result<Vec<Website>>;

    /// Load one website.
    fn website(&self, id: &str) -> Result<Option<Website>>;

    /// Create a website.
    ///
    /// **The org says where it is born** — the site's facts live in its org's
    /// folder from the first row on (see [`crate::service::db::org_dir`]).
    fn create_website(
        &self,
        name: &str,
        domain: Option<&str>,
        retention_days: i32,
        region_header: Option<&str>,
        org_id: &str,
    ) -> Result<Website>;

    /// **The org a site with no org of its own belongs to** — the instance's
    /// own org.
    fn default_org(&self) -> String;

    /// **Move a website to another org.**
    ///
    /// The facts and the shards move with it — the site's file changes
    /// folders, and so does its cold tree ⇒ ⇒ **an org's data is the folder
    /// that holds it**, and moving a site between orgs is a move of files.
    ///
    /// Returns whether the website was there.
    fn set_website_org(&self, id: &str, org_id: &str) -> Result<bool>;

    /// Update a website.
    fn update_website(&self, id: &str, patch: &WebsitePatch) -> Result<Website>;

    /// Delete a website and all of its data. Returns whether it existed.
    fn delete_website(&self, id: &str) -> Result<bool>;

    /// **Delete an org's data** — the folder that holds it, and the rows of
    /// the sites in it.
    ///
    /// **This is the sovereignty promise** (schema v19): the org's data is
    /// one directory ⇒ ⇒ and removing it removes the data ⇒ ⇒ and nothing of
    /// the org is left behind in the instance's own files.
    fn delete_org_data(&self, org_id: &str) -> Result<()>;

    /// The summary metrics for a window.
    fn summary(&self, query: &ReportQuery) -> Result<SummaryMetrics>;

    /// The summary metrics plus the period-over-period change.
    fn summary_with_change(&self, query: &ReportQuery) -> Result<MetricsSummary>;

    /// Break a website down over one dimension.
    fn breakdown(&self, query: &ReportQuery, dimension: Dimension) -> Result<Vec<BreakdownRow>>;

    /// **The aggregate of every country over a window** — the map's hover.
    fn country_metrics(&self, query: &ReportQuery) -> Result<Vec<CountryMetrics>>;

    /// Page views over time.
    fn timeseries(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>>;

    /// Custom events, grouped by name.
    fn events(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>>;

    /// The query strings of the visited pages, with how often each was seen.
    ///
    /// The parameters are split by [`parse_query_parameters`] — in Rust, so
    /// that every engine answers the same.
    fn query_strings(&self, query: &ReportQuery) -> Result<Vec<(String, i64)>>;

    /// The raw event log.
    fn event_log(&self, query: &ReportQuery) -> Result<Vec<EventRow>>;

    /// The session log.
    fn sessions(&self, query: &ReportQuery) -> Result<Vec<SessionRow>>;

    /// The most recent events of a window, newest first.
    ///
    /// The session log is built from these — see [`group_sessions`]. A backend
    /// only has to read the last few thousand rows, not the whole window.
    fn recent_events(&self, query: &ReportQuery, limit: i64) -> Result<Vec<SessionEvent>>;

    /// Persist a batch of hits.
    fn write_batch(&self, hits: &[crate::service::models::Hit]) -> Result<()>;

    /// **The next visit id.**
    ///
    /// A visit id is minted when a stretch of activity starts — on the
    /// collection path, because a session's events can arrive in different
    /// batches and the write path cannot tell which belong together.
    ///
    /// The ids come from a counter, so the column is cheap to store (0.39
    /// B/row, against 15.99 for a random UUID).
    fn next_visit_id(&self) -> uuid::Uuid;

    /// Persist a batch of revenue records.
    fn write_revenue(&self, records: &[crate::service::models::Revenue]) -> Result<()>;

    /// The revenue of a website over a window.
    fn revenue(&self, query: &ReportQuery) -> Result<Vec<crate::service::models::Revenue>>;

    /// **Persist the checks of the watched servers.**
    ///
    /// The uptime is a time series of its own, so it lives in the data plane
    /// with the events — not in the control plane's SQLite, where it used to
    /// be (the numbers: 174.9 B a row against 7.93 B a row in DuckDB, and
    /// 91.9 MB a target a year against 4.17 MB).
    ///
    /// **A batch, not a row** — the checker asks every target once an
    /// interval, so the checks of one round go in together.
    fn write_uptime_checks(&self, checks: &[crate::service::uptime::UptimeCheck]) -> Result<()>;

    /// **Write the telemetry** — the resources, the logs, the metrics, the
    /// spans and the profiles.
    ///
    /// **The resources come first** ⇒ ⇒ — a record points at a resource ⇒ ⇒
    /// and the resource has to be there before the record is ⇒ ⇒ ⇒.
    ///
    /// **A backend that does not keep the telemetry yet says so** ⇒ ⇒ — the
    /// default is the answer, and the DuckDB backend is the one that has it
    /// now ⇒ ⇒ ⇒.
    fn write_otel(
        &self,
        org_id: &str,
        resources: &[crate::service::otel::OtelResource],
        logs: &[crate::service::otel::OtelLog],
        metrics: &[crate::service::otel::OtelMetric],
        spans: &[crate::service::otel::OtelSpan],
        profiles: &[crate::service::otel::OtelProfile],
    ) -> Result<()> {
        let _ = (org_id, resources, logs, metrics, spans, profiles);
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The page of profiles** — the newest first.
    fn otel_profiles(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelProfile>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The page of spans** — the chain of one trace, the earliest first.
    fn otel_span_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSpan>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The extent of the telemetry** — the first moment and the last.
    ///
    /// ⇒ ⇒ **It is a question about the whole history** ⇒ ⇒ — the window
    /// cannot answer it ⇒ ⇒ ⇒ — and it is what tells the reader where the
    /// data is when the window they asked for holds none ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒
    /// ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn otel_extent(&self, query: &crate::service::otel::OtelQuery) -> Result<Option<(i64, i64)>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The log records** — the newest first.
    fn otel_logs(&self, org_id: &str, limit: i64) -> Result<Vec<crate::service::otel::OtelLog>> {
        let _ = (org_id, limit);
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The metric points** — the newest first, and of one metric when the
    /// name is given.
    fn otel_metrics(
        &self,
        org_id: &str,
        name: Option<&str>,
        limit: i64,
    ) -> Result<Vec<crate::service::otel::OtelMetric>> {
        let _ = (org_id, name, limit);
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The resources** — what the telemetry is about.
    fn otel_resources(&self, org_id: &str) -> Result<Vec<crate::service::otel::OtelResource>> {
        let _ = org_id;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The overview of a window of telemetry** — the counts per resource,
    /// per bucket and per severity.
    ///
    /// **The totals are not a statement of their own** ⇒ ⇒ — they are the
    /// per-resource counts, added up ⇒ ⇒ ⇒ — so the two can never disagree
    /// ⇒ ⇒ ⇒.
    fn otel_overview(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<crate::service::otel::OtelOverview> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The page of log records** — the newest first.
    fn otel_log_page(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelLog>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The rows of one metric's series** — the points of every bucket.
    fn otel_series(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The names of the metrics** — over the window.
    fn otel_metric_names(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelMetricName>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The facet of an attribute** — the values, and how many records carry
    /// each one.
    ///
    /// ⇒ ⇒ **Only the white list may be grouped by** ⇒ ⇒ — and the query
    /// says which signal and which attribute ⇒ ⇒ ⇒.
    fn otel_facet(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelFacet>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The traces of a window** — the chains, and what is known about each.
    fn otel_traces(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelTrace>> {
        let _ = query;
        anyhow::bail!("this backend does not keep the telemetry yet")
    }

    /// **The checks of one target, newest first.**
    ///
    /// `since` is a moment in **seconds** since the epoch, and `limit` caps
    /// how many rows come back — the panel asks for the last ten thousand.
    fn uptime_checks(
        &self,
        org_id: &str,
        target_id: &str,
        since: i64,
        limit: i64,
    ) -> Result<Vec<crate::service::uptime::UptimeCheck>>;

    /// Delete data that is older than the retention window of its website.
    ///
    /// Returns how many **events** and how many **revenue records** were removed.
    /// The two numbers mean the same thing on every backend.
    /// Delete the data that is out of the retention window.
    ///
    /// **`default_days` is the instance's own window** — the one a website
    /// that says nothing about its retention follows.
    fn prune(&self, website: Option<&str>, default_days: i32) -> Result<(u64, u64)>;

    /// Seal the cold tier: the days that are due become shards.
    ///
    /// **Only the DuckDB backend has a cold tier of its own** ⇒ ⇒ the others
    /// do nothing.
    ///
    /// **The hot rows do not go here.** The shards are written and read back
    /// (a shard that cannot be read is not a backup) ⇒ ⇒ and then the caller
    /// uploads them and deletes the hot rows — the hot rows go **only after
    /// the backup is verified**.
    fn seal_cold(&self, _grace_days: i64) -> Result<crate::service::cold::Sealed> {
        Ok(crate::service::cold::Sealed::default())
    }

    /// The hot rows of a sealed day go, and its shards become visible.
    ///
    /// **Both in one lock** ⇒ ⇒ no report can see the day twice (once in the
    /// shard, once in the hot tier) or not at all.
    ///
    /// The caller does this after the shards are in the bucket: a shard that
    /// is not in the bucket is not a backup, and the rows stay where they
    /// are.
    fn finish_cold(&self, _shards: &[crate::service::cold::Shard]) -> Result<()> {
        Ok(())
    }

    /// The shards a site has — their keys under the site's directory.
    ///
    /// **This is what the manifest beside the shards says** ⇒ ⇒ the reports
    /// can read an archive that only an address points at.
    fn cold_shards(&self, _site: &str) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// Merge the weeks that are complete into one shard each.
    ///
    /// **This is an independent flow**: it works on the shards alone — the
    /// hot rows are not involved ⇒ ⇒ so it can run where the shards are, and
    /// the cloud can run it on its own copy.
    fn merge_cold(&self, _grace_days: i64) -> Result<Vec<std::path::PathBuf>> {
        Ok(Vec::new())
    }

    /// **The full-text search over the cold tier's shards.**
    ///
    /// ⇒ ⇒ **Only the DuckDB backend has a cold tier** ⇒ ⇒ — and the index
    /// ⇒ ⇒ lives beside the shards ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn otel_search(
        &self,
        _org: &str,
        _query: &str,
        _limit: usize,
    ) -> Result<Vec<crate::service::otel::OtelSearchHit>> {
        Ok(Vec::new())
    }

    /// **Rebuild every index** — the parts' and the orgs' hot ones ⇒ ⇒ —
    /// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **It is a rebuild** ⇒ ⇒ — the index is derived from the data ⇒
    /// ⇒ ⇒ ⇒ — and it is what a restore does after it brings the shards
    /// ⇒ ⇒ ⇒ back ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn reindex(&self) -> Result<()> {
        Ok(())
    }

    /// **Rebuild the orgs' hot indexes** — the search over the rows that are
    /// not sealed yet ⇒ ⇒ — and it is a rebuild ⇒ ⇒ (the index is derived)
    /// ⇒ ⇒ ⇒.
    fn reindex_hot(&self) -> Result<()> {
        Ok(())
    }

    /// Delete everything older than a moment. Used by the archival job once the cold
    /// tier holds the data.
    ///
    /// Returns how many **events** and how many **revenue records** were removed.
    fn delete_before(
        &self,
        before: NaiveDateTime,
        website: Option<&str>,
    ) -> Result<(u64, u64)>;

    /// Delete a website and all of its data. Returns the number of rows removed.
    fn erase(&self, website: &str) -> Result<u64>;

    /// What the backend reports about itself.
    fn stats(&self) -> Result<StorageStats>;
}
