//! The ClickHouse backend.
//!
//! ClickHouse is a column store built for the **big** tables: the rows are
//! stored in parts, sorted by a key, and compressed by a codec per column. It
//! is the engine a site with tens of millions of page views wants — and it is
//! the engine a small box does not want, because a part is a file and a merge
//! is work.
//!
//! **The numbers are the same as everywhere else.** The statements are the
//! shared ones (see [`crate::service::query`]), and ClickHouse runs them: the
//! 口径 does not change.
//!
//! **And they are written in the form every server reads** ⇒ ⇒ ⇒ — a
//! `CASE WHEN` and not a `FILTER (WHERE …)` ⇒ ⇒ ⇒ (the `FILTER` clause is
//! young) ⇒ ⇒ ⇒ and a `countDistinct(x)` and not a `COUNT(DISTINCT x)` ⇒ ⇒ ⇒
//! ⇒ (that spelling is younger still) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so the oldest server
//! we support answers the same questions as the newest one ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! # The four things that are ClickHouse's own
//!
//! 1. **The tables are MergeTrees.** A table is a set of parts, sorted by a
//!    key ⇒ ⇒ the **order by** key is part of the shape, and it is chosen the
//!    way ClickHouse is used: the site and the moment, which are what every
//!    report filters by.
//! 2. **The visitor's id is a number.** ClickHouse has no blob type, so the
//!    eight bytes go in as a `UInt64` — the same sixty-four bits.
//! 3. **The moments are milliseconds.** `DateTime64(3)`, where the other
//!    engines keep microseconds. The reports count in microseconds, so the
//!    dialect converts — and the *session's length* is therefore measured in
//!    milliseconds too, which is the resolution the number has anyway.
//! 4. **The rows are written over HTTP**, in ClickHouse's own JSON format —
//!    the way a client that has no driver writes. The product already has an
//!    HTTP client in the tree, so there is nothing to install.
//!
//! ⇒ ⇒ Everything else — the columns, the values, the questions — is ours.

use std::path::Path;
use std::sync::Mutex;

use anyhow::{Context, Result};
use chrono::NaiveDateTime;
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::service::models::{
    BreakdownRow, CountryMetrics, EventRow, Hit, MetricsSummary, MetricValue, Revenue, SessionRow,
    Website,
};
use crate::service::query::{Dialect, Granularity, Param, Statement};
use crate::service::storage::{
    group_sessions, session_scan_limit, Dimension, ReportQuery, SessionEvent, Storage,
    StorageStats, SummaryMetrics, WebsitePatch,
};

/// How ClickHouse spells the kinds.
pub struct Ch;

impl crate::service::schema::Types for Ch {
    fn row_id(&self) -> String {
        "UInt64".to_string()
    }
    fn text(&self) -> String {
        "String".to_string()
    }
    fn uuid(&self) -> String {
        "UUID".to_string()
    }
    /// **The visitor's id is eight bytes** ⇒ **a UInt64 holds them exactly**.
    fn blob(&self) -> String {
        "UInt64".to_string()
    }
    fn event_id(&self) -> String {
        "UUID".to_string()
    }
    fn int(&self) -> String {
        "Int64".to_string()
    }
    fn small(&self) -> String {
        "UInt16".to_string()
    }
    fn real(&self) -> String {
        "Float64".to_string()
    }
    /// **Milliseconds** — the resolution ClickHouse's `DateTime64` is given.
    fn time(&self) -> String {
        "DateTime64(3)".to_string()
    }
    fn time_nano(&self) -> String {
        // **The telemetry's kind** — nanoseconds, and not the web's
        // milliseconds.
        "DateTime64(9)".to_string()
    }
    fn bool(&self) -> String {
        "Bool".to_string()
    }
    /// **The type is written without a space** (`Map(String,String)`) — the
    /// declarations are split on `", "` to put the codecs on, and a space
    /// inside the type would split it in the wrong place.
    fn map(&self, value: crate::service::schema::MapValue) -> String {
        match value {
            crate::service::schema::MapValue::Text => "Map(String,String)".to_string(),
            crate::service::schema::MapValue::Real => "Map(String,Float64)".to_string(),
            crate::service::schema::MapValue::Time => "Map(String,DateTime64(3))".to_string(),
        }
    }

    /// **ClickHouse says "may be null" in the type** — `Nullable(String)`.
    ///
    /// ⇒ ⇒ **A map is the exception**: "Nested type Map cannot be inside
    /// Nullable type" ⇒ ⇒ the map is a map, and an empty one is what "no
    /// property of this kind" means — the same thing the other engines say
    /// with a null.
    fn nullable(&self, type_name: &str) -> String {
        if type_name.starts_with("Map(") {
            return type_name.to_string();
        }
        format!("Nullable({type_name})")
    }
}

/// How ClickHouse spells the things that differ.
///
/// Everything else — the columns, the conditions, the counts — is in the
/// shared queries (see [`crate::service::query`]).
pub struct ChDialect;

impl Dialect for ChDialect {
    /// **The marker of a placeholder.** The engine that runs the statement
    /// knows what every value is — a text, a moment, a number — and puts it
    /// in (see [`bind`]).
    fn placeholder(&self, n: usize) -> String {
        format!("{{p{n}}}")
    }

    /// **ClickHouse has no `ESCAPE` clause before 26.x** ⇒ ⇒ ⇒ — so the
    /// "contains" takes the other road: `position` ⇒ ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **And it is the same answer** ⇒ ⇒ ⇒ ⇒ — the term is in the text,
    /// in any case, and the wildcards of the term are literal in both
    /// spellings ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn contains(&self, column: &str, placeholder: &str, term: &str) -> (String, crate::service::query::Param) {
        (
            format!("position(LOWER({column}), {placeholder}) > 0"),
            crate::service::query::Param::Text(term.to_lowercase()),
        )
    }

    /// **ClickHouse reads `countDistinct(x)`** — the `COUNT(DISTINCT x)`
    /// spelling arrived in ClickHouse 26.x, and the older servers say
    /// "aggregate function COUNT requires zero or one argument".
    fn count_distinct(&self, expr: &str) -> String {
        format!("countDistinct({expr})")
    }

    /// **The moments are milliseconds here**, so they have to be counted.
    fn epoch_us(&self, expr: &str) -> String {
        format!("toUnixTimestamp64Micro({expr})")
    }

    fn greatest(&self, a: &str, b: &str) -> String {
        format!("greatest({a}, {b})")
    }

    fn cast_double(&self, expr: &str) -> String {
        format!("toFloat64({expr})")
    }

    /// **The bucket is a text**, and it is the text the other engines write:
    /// `2026-06-01T13:00:00Z`.
    ///
    /// ⇒ ⇒ `%i` is the minute in ClickHouse's own format — `%M` is the **name**
    /// of the month.
    fn bucket(&self, granularity: Granularity, expr: &str) -> String {
        // **The minutes are written out** ⇒ ⇒ ⇒ — and not with `%i` ⇒ ⇒ ⇒ ⇒
        // (that specifier is young: the old servers read `%M` there, and `%M`
        // is the **month's name** on the new ones ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ ⇒.
        //
        // ⇒ ⇒ **The minutes are always zero** ⇒ ⇒ ⇒ ⇒ — a bucket is cut on
        // the hour at worst ⇒ ⇒ ⇒ ⇒ and the other engines write them out the
        // same way ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let (call, format) = match granularity {
            Granularity::Hour => (format!("toStartOfHour({expr})"), "%Y-%m-%dT%H:00:00Z"),
            Granularity::Day => (format!("toStartOfDay({expr})"), "%Y-%m-%dT00:00:00Z"),
            // **Mode 1 is Monday** ⇒ ⇒ (mode 0 is **Sunday** in ClickHouse ⇒ ⇒
            // — and the other engines cut the week on Monday ⇒ ⇒ ⇒ — so the
            // same number on every backend ⇒ ⇒ ⇒).
            Granularity::Week => (format!("toStartOfWeek({expr}, 1)"), "%Y-%m-%dT00:00:00Z"),
            Granularity::Month => (format!("toStartOfMonth({expr})"), "%Y-%m-%dT00:00:00Z"),
        };
        format!("formatDateTime({call}, '{format}')")
    }

    /// **ClickHouse keeps every site in one table**, so the fact table is
    /// reached without a qualifier — the row's own `website_id` says which
    /// site it belongs to.
    fn event_table(&self, _website_id: &str) -> String {
        "website_event".to_string()
    }

    fn revenue_table(&self, _website_id: &str) -> String {
        "revenue".to_string()
    }

    /// **ClickHouse prints a uuid in the standard form** — the same string
    /// DuckDB prints for its uuid column.
    fn event_id_text(&self, expr: &str) -> String {
        format!("toString({expr})")
    }

    // -- the telemetry --

    /// **ClickHouse keeps every org in one database** ⇒ ⇒ — so the table is
    /// reached without a qualifier ⇒ ⇒ ⇒ — and the row's own `org_id` says
    /// which org it belongs to ⇒ ⇒ ⇒.
    fn otel_table(&self, _org_id: &str, table: &str) -> crate::service::query::OtelTable {
        crate::service::query::OtelTable::named(table)
    }

    /// **ClickHouse keeps the moments as `DateTime64(9)`** ⇒ ⇒ — so they have
    /// to be counted ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The column is named with its table** ⇒ ⇒ — ClickHouse reads an
    /// alias in the same list as the column it is made of ⇒ ⇒ ⇒.
    fn epoch_ns(&self, qualifier: &str, column: &str) -> String {
        format!("toUnixTimestamp64Nano({qualifier}.{column})")
    }

    /// **ClickHouse's `fromUnixTimestamp64Nano`** ⇒ ⇒ — it takes the
    /// nanoseconds and gives the moment ⇒ ⇒ ⇒.
    fn ns_moment(&self, expr: &str) -> String {
        format!("fromUnixTimestamp64Nano({expr})")
    }

    /// **ClickHouse's `/` is a float division** ⇒ ⇒ — and a double cannot
    /// hold a moment (nineteen digits) ⇒ ⇒ ⇒ — so `intDiv` is used ⇒ ⇒ ⇒.
    fn ns_bucket(&self, expr: &str, width: i64) -> String {
        format!("(intDiv({expr}, {width}) * {width})")
    }

    /// **ClickHouse has a map type** ⇒ ⇒ — and the value of a key is read
    /// with the index ⇒ ⇒ ⇒.
    fn attr_value(&self, column: &str, key: &str) -> String {
        format!("{column}['{key}']")
    }

    /// **A key that is not there is the empty text** ⇒ ⇒ — ClickHouse says
    /// so, and that would make `!=` match every row that has no such
    /// attribute ⇒ ⇒ ⇒ — so the key is asked for first ⇒ ⇒ ⇒.
    fn attr_text(&self, column: &str, key: &str) -> String {
        format!("if(mapContains({column}, '{key}'), {column}['{key}'], NULL)")
    }

    /// **The same for a number** ⇒ ⇒ — and a key that is not there is zero
    /// in ClickHouse ⇒ ⇒ ⇒ — which would make every count wrong ⇒ ⇒ ⇒.
    fn attr_number(&self, column: &str, key: &str) -> String {
        format!("if(mapContains({column}, '{key}'), {column}['{key}'], NULL)")
    }

    /// **ClickHouse's `position`** ⇒ ⇒ — it says where the text is in the
    /// string ⇒ ⇒ ⇒.
    fn contains_text(&self, column: &str, placeholder: &str) -> String {
        format!("position(lower({column}), {placeholder}) > 0")
    }

    /// **The search is inside the guard** ⇒ ⇒ — the text of a key that is
    /// not there would be NULL ⇒ ⇒ ⇒ — and `position` wants a string ⇒ ⇒
    /// ⇒ — so the whole condition is asked for inside it ⇒ ⇒ ⇒.
    fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String {
        format!(
            "if(mapContains({column}, '{key}'), position(lower({column}['{key}']), {placeholder}) > 0, 0)"
        )
    }

    /// **ClickHouse spells a number as text** ⇒ ⇒ — and it says `500` where
    /// DuckDB says `500.0` ⇒ ⇒ ⇒ — so the number is made whole again in one
    /// place ⇒ ⇒ ⇒ (see [`crate::service::otel::number_text`]) ⇒ ⇒ ⇒.
    fn as_text(&self, expr: &str) -> String {
        format!("toString({expr})")
    }
}

/// The columns whose values are **few** — the browser, the region, the
/// screen: ClickHouse keeps a dictionary for them (`LowCardinality`), and
/// **the dictionary is compressed too**.
pub const LOW_CARDINALITY: &[&str] = &[
    "browser",
    "browser_version",
    "os",
    "os_version",
    "device",
    "screen",
    "language",
    "region",
    "subdivision",
    "city",
    "channel",
    "referrer_name",
    "referrer_domain",
    "hostname",
    "event_type",
    "event_name",
    "tag",
    "utm_source",
    "utm_medium",
    "utm_campaign",
    "utm_content",
    "utm_term",
];

/// The columns that hold a **number with a fraction** — the coordinates and
/// the web vitals.
///
/// **They do not want the same codec** (measured on our own data, 2026-11-28,
/// 2,767,665 rows):
///
/// | codec | the five vitals | the two coordinates |
/// | --- | ---: | ---: |
/// | none (the default, `LZ4`) | 41.7 MB | 8.8 MB |
/// | `ALP` | **16.9 MB** | 13.9 MB |
/// | `ZSTD(1)` | 29.0 MB | **3.3 MB** |
/// | `Gorilla` | 65.2 MB | 14.0 MB |
/// | `DoubleDelta, ZSTD(1)` | 57.8 MB | 10.1 MB |
///
/// ⇒ ⇒ **The vitals are round numbers** (milliseconds, and a score in a
/// thousandth) ⇒ ⇒ `ALP` — the codec that stores a float as an integer plus
/// an exponent — squeezes them to a third.
/// ⇒ ⇒ **The coordinates have many decimals** ⇒ ⇒ `ALP` loses on them, and
/// `ZSTD(1)` wins instead.
///
/// ⇒ ⇒ **But the vitals do not use `ALP`** ⇒ ⇒ ⇒ — the decision of
/// 2026-12-31 (mneme#527) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **and the two reasons are about the
/// server, not about the data** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒:
///
/// ⇒ ⇒ **One: `ALP` is new** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — it appeared in ClickHouse 26.3
/// (March 2026) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ experimental until 26.9 ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ and
/// **allowed by default only from 26.11** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so it decides
/// **which servers we can run on at all** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
/// ⇒ ⇒ **And the floor without it is 23.8** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **Two: `ALP` compresses the values and not the null map** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// — ClickHouse's `Nullable(T)` carries a null map of **one byte per row per
/// column** (see mneme#284) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so on a site that reports no
/// vitals at all (the tracker does not send them by default) the five columns
/// cost **5.09 B/row with `ALP` and 0.03 B/row with `ZSTD(1)`** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒ — measured on the real corpus, 2,892,125 rows, 2026-12-31 ⇒ ⇒ ⇒ ⇒.
const VITALS: &[&str] = &["lcp", "inp", "cls", "fcp", "ttfb"];

/// The two coordinates — `ZSTD(1)`, like the vitals (see [`VITALS`]).
const COORDINATES: &[&str] = &["latitude", "longitude"];

/// The moments — the two columns the reports filter and group by.
///
/// **`Delta` before `ZSTD(1)`**: the rows of a part are ordered by the key,
/// and the key starts with the moment ⇒ ⇒ so the moments **rise** through the
/// part ⇒ ⇒ and the difference between two neighbours is small ⇒ ⇒ `Delta`
/// turns a millisecond into a byte before `ZSTD` sees it.
const MOMENTS: &[&str] = &["created_at", "session_start"];

/// **The order by key of the event table** — ours.
///
/// The site, the day, the session's start, the visit id.
/// ⇒ ⇒ **Every column of the key has one job.**
/// ⇒ ⇒ The **day** is `toDate(created_at)` — the column the reports filter on
/// ⇒ ⇒ so the index skips the blocks it does not need.
/// ⇒ ⇒ The **session's start** is constant within a visit ⇒ ⇒ so the rows of
/// a visit come together, and the time's neighbourhood is kept.
/// ⇒ ⇒ The **visit id** at the end is what keeps them apart: it is **unique**,
/// so the rows of a visit sit next to each other **whatever the data looks
/// like**.
///
/// ⇒ ⇒ **The session's start is there as `ifNull(…)`** — a sorting key may
/// not hold a nullable column ("allow_nullable_key is disabled"), and the
/// rows without a start (a session the client named itself) sort with the
/// ones that start at the epoch.
pub const EVENT_KEY: &str =
    "(website_id, toDate(created_at), ifNull(session_start, toDateTime64(0, 3)), visit_id)";

/// **The version of the server** — what it says about itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct ServerVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl std::fmt::Display for ServerVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

/// **The oldest ClickHouse we run on** — measured, not guessed.
///
/// **The tables are written in the dialect of a day** ⇒ ⇒ ⇒ and the oldest
/// server that reads them is the one that matters ⇒ ⇒ ⇒ ⇒.
/// **Measured on 2026-12-31** ⇒ ⇒ ⇒ ⇒: the fourteen tables are created on
/// 22.11 · 23.3 · 23.8 · 24.3 · 25.3 · 26.x ⇒ ⇒ ⇒ ⇒ — the spellings that
/// need a newer server are gone (the key is the `ORDER BY`, and the vitals
/// use `ZSTD(1)`) ⇒ ⇒ ⇒ ⇒.
pub const MINIMUM_VERSION: ServerVersion = ServerVersion {
    major: 22,
    minor: 11,
    patch: 0,
};

/// **The codecs** — one rule, measured on our own data (2026-11-28).
///
/// * the strings ⇒ `ZSTD(3)`;
/// * the few values ⇒ a dictionary (`LowCardinality`) **and** `ZSTD(3)` on it;
/// * the ids (`UUID` · `UInt64`) ⇒ `ZSTD(3)` as well;
/// * the moments ⇒ `Delta, ZSTD(1)` (see [`MOMENTS`]);
/// * the web vitals ⇒ `ZSTD(1)` (see [`VITALS`]);
/// * the coordinates ⇒ `ZSTD(1)` (see [`VITALS`]).
///
/// ⇒ ⇒ Together: the event table went from **16.94 MB to 10.65 MB** on the
/// same 562,943 rows, with the same query times.
///
/// **And the key is not spelled on the column** ⇒ ⇒ ⇒ — ClickHouse's primary
/// key is the `ORDER BY` ⇒ ⇒ ⇒ and the column-level spelling
/// (`id String PRIMARY KEY`) is **not readable before 23.8** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so
/// it says the same thing and takes away a server ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn codecs(declaration: &str) -> String {
    declaration
        .split(", ")
        .map(|column| {
            let Some((name, kind)) = column.split_once(' ') else {
                return column.to_string();
            };
            // **The key** — it is the `ORDER BY`, so the column does not say it.
            let kind = kind.strip_suffix(" PRIMARY KEY").unwrap_or(kind);
            // **The type** — the dictionary goes inside it, and the nullability
            // stays: the dictionary holds the values that are there, and the
            // ones that are not are still not there.
            let (kind, codec) = if LOW_CARDINALITY.contains(&name) {
                let inner = match kind.strip_prefix("Nullable(").and_then(|r| r.strip_suffix(')')) {
                    Some(rest) => format!("Nullable({rest})"),
                    None => kind.to_string(),
                };
                (format!("LowCardinality({inner})"), "ZSTD(3)")
            } else if VITALS.contains(&name) || COORDINATES.contains(&name) {
                (kind.to_string(), "ZSTD(1)")
            } else if MOMENTS.contains(&name) {
                (kind.to_string(), "Delta, ZSTD(1)")
            } else {
                (kind.to_string(), "ZSTD(3)")
            };
            format!("{name} {kind} CODEC({codec})")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The tables of the schema, as ClickHouse spells them.
///
/// **One statement per table** — ClickHouse does not take several statements
/// in one request.
pub fn ddl() -> Vec<String> {
    vec![
        format!(
            "CREATE TABLE IF NOT EXISTS website_event (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             PARTITION BY toYYYYMM(created_at)\n\
             ORDER BY {EVENT_KEY}\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::EVENT, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS revenue (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY (website_id, created_at)\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::REVENUE, &Ch))
        ),
        // **The sites are small and they change** ⇒ ⇒ a ReplacingMergeTree
        // keeps the newest row of each site, and the version is the moment it
        // was changed.
        format!(
            "CREATE TABLE IF NOT EXISTS website (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree(updated_at)\n\
             ORDER BY id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::WEBSITE, &Ch))
        ),
        // **The checks of the watched servers** — the uptime's own time
        // series. **The order is the target and the moment** — the panel asks
        // for one target's checks, newest first.
        format!(
            "CREATE TABLE IF NOT EXISTS uptime_check (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY (target_id, checked_at)\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::UPTIME_CHECK, &Ch))
        ),
        // **The telemetry** — the OpenTelemetry family.
        //
        // **The resources are small and they change** ⇒ ⇒ a ReplacingMergeTree
        // keeps the newest row of each resource ⇒ ⇒ — and the well-known
        // attributes of a resource are the same shape ⇒ ⇒ (one row per
        // resource) ⇒ ⇒ ⇒.
        format!(
            "CREATE TABLE IF NOT EXISTS otel_resource (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_RESOURCE, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_host (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_HOST, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_container (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_CONTAINER, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_cloud (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_CLOUD, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_process (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_PROCESS, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_service (\n  {}\n)\n\
             ENGINE = ReplacingMergeTree\n\
             ORDER BY resource_id\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_SERVICE, &Ch))
        ),
        // **The signals are a time series** ⇒ ⇒ a MergeTree ordered by the
        // moment ⇒ ⇒ — the metric by its name first (a query asks about one
        // metric) ⇒ ⇒ and the log by the moment alone ⇒ ⇒ ⇒.
        format!(
            "CREATE TABLE IF NOT EXISTS otel_metric (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY (name, timestamp)\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_METRIC, &Ch))
        ),
        format!(
            "CREATE TABLE IF NOT EXISTS otel_log (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY timestamp\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_LOG, &Ch))
        ),
        // **The spans are read one trace at a time** ⇒ ⇒ — the trace is the
        // first key and the moment is the second ⇒ ⇒ ⇒ — so a trace's chain
        // is a range of one key ⇒ ⇒ ⇒.
        format!(
            "CREATE TABLE IF NOT EXISTS otel_span (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY (trace_id, start_timestamp)\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_SPAN, &Ch))
        ),
        // **The profiles are a time series** ⇒ ⇒ — a MergeTree ordered by
        // the moment ⇒ ⇒ ⇒ — and the moment is the profile's own ⇒ ⇒ ⇒.
        //
        // ⇒ ⇒ **The table has no key of its own** ⇒ ⇒ — the schema gives it
        // none ⇒ ⇒ (the same as the log table and the span table) ⇒ ⇒ ⇒ —
        // and the order here is the engine's business ⇒ ⇒ ⇒.
        format!(
            "CREATE TABLE IF NOT EXISTS otel_profile (\n  {}\n)\n\
             ENGINE = MergeTree\n\
             ORDER BY start_timestamp\n\
             SETTINGS index_granularity = 8192",
            codecs(&crate::service::schema::columns_ddl(crate::service::schema::OTEL_PROFILE, &Ch))
        ),
    ]
}

/// **The columns the telemetry tables do not have** ⇒ ⇒ — and they are
/// added, so the rows of an older database stay ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn sync_telemetry_columns(backend: &ClickHouseBackend, database: &str) -> Result<()> {
    let tables: Vec<(&str, &[crate::service::schema::Column])> = vec![
        ("otel_resource", crate::service::schema::OTEL_RESOURCE),
        ("otel_host", crate::service::schema::OTEL_HOST),
        ("otel_container", crate::service::schema::OTEL_CONTAINER),
        ("otel_cloud", crate::service::schema::OTEL_CLOUD),
        ("otel_process", crate::service::schema::OTEL_PROCESS),
        ("otel_service", crate::service::schema::OTEL_SERVICE),
        ("otel_metric", crate::service::schema::OTEL_METRIC),
        ("otel_log", crate::service::schema::OTEL_LOG),
        ("otel_span", crate::service::schema::OTEL_SPAN),
        ("otel_profile", crate::service::schema::OTEL_PROFILE),
    ];
    for (table, columns) in tables {
        let rows = backend.rows(&format!(
            "SELECT name FROM system.columns WHERE database = '{database}' AND table = '{table}'"
        ))?;
        let existing: Vec<String> = rows
            .iter()
            .filter_map(|row| row.get("name").and_then(|value| value.as_str().map(String::from)))
            .collect();
        for column in crate::service::schema::missing_columns(&existing, columns) {
            let declaration = crate::service::schema::column_ddl(column, &Ch);
            backend.execute(&format!(
                "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {declaration}"
            ))?;
        }
    }
    Ok(())
}

/// A ClickHouse backend.
pub struct ClickHouseBackend {
    /// The HTTP interface, without a trailing slash.
    url: String,
    /// The database the tables live in.
    database: String,
    /// The user (ClickHouse's default has no user).
    user: Option<String>,
    /// The password.
    password: Option<String>,
    /// The instance half of the ids (see [`crate::service::event_id`]).
    instance: u128,
    /// The counter behind the event ids.
    events: Mutex<u64>,
    /// The counter behind the visit ids.
    visits: Mutex<u64>,
    /// **The settings this server knows** — some of them are young, and a
    /// server that does not know one says "unknown setting" and refuses the
    /// whole request.
    settings: Settings,
}

/// **The settings the server may or may not know** — measured on 2026-12-31.
///
/// | setting | 22.11 | 23.3 | 23.8 | 24.3+ |
/// |---|---|---|---|---|
/// | `session_timezone` | —— | —— | yes | yes |
/// | `apply_mutations_on_fly` | —— | —— | —— | yes |
#[derive(Debug, Clone, Copy, Default)]
struct Settings {
    /// **The session runs in UTC** — the setting that says so.
    session_timezone: bool,
    /// **The deletes are applied on the fly** — a mutation that has not been
    /// merged yet is still counted without it.
    mutations_on_fly: bool,
}

impl ClickHouseBackend {
    /// Connect to a server and make sure the schema exists.
    ///
    /// The address is the HTTP interface (`http://host:8123`), the database is
    /// created when it is not there. The instance's own directory holds the
    /// **instance half** — the bits that say which instance minted an id —
    /// because there is no file of our own to keep it in.
    pub fn connect(
        url: &str,
        database: &str,
        instance_dir: &Path,
        user: Option<&str>,
        password: Option<&str>,
    ) -> Result<Self> {
        let url = url.trim_end_matches('/').to_string();
        let backend = ClickHouseBackend {
            url,
            database: database.to_string(),
            user: user.map(|value| value.to_string()),
            password: password.map(|value| value.to_string()),
            instance: 0,
            events: Mutex::new(0),
            visits: Mutex::new(0),
            settings: Settings::default(),
        };

        // The database first — the tables live in it. **The statement that
        // makes it cannot name it**: a database that is not there yet is what
        // the server answers "not found" about.
        backend.send(None, &format!("CREATE DATABASE IF NOT EXISTS {database}"))?;
        // **The version** — before the tables, because an old server answers
        // "syntax error" about the tables and nobody knows what to do with
        // that. **It says what it is instead** ⇒ ⇒ ⇒.
        let version = backend.server_version()?;
        if version < MINIMUM_VERSION {
            anyhow::bail!(
                "this ClickHouse is too old for sumimi: it needs {MINIMUM_VERSION} or newer, \
                 and this one is {version} — the tables sumimi writes use the column types \
                 and the codecs of that era"
            );
        }
        // **The settings it knows** — and the timezone it runs in.
        let settings = backend.server_settings()?;
        let backend = ClickHouseBackend { settings, ..backend };
        for statement in ddl() {
            backend.execute(&statement)?;
        }
        // **The columns the telemetry tables do not have** ⇒ ⇒ — a database
        // of an older shape ⇒ ⇒ ⇒ — and they are added, so the rows stay ⇒
        // ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        sync_telemetry_columns(&backend, database)?;

        let instance = instance_half(instance_dir)?;
        let backend = ClickHouseBackend {
            instance,
            ..backend
        };
        // **The counters start above the ones that are in the table** — a
        // restart must not hand out an id that is already there.
        let events = backend.largest_counter(crate::service::event_id::VERSION)?;
        let visits = backend.largest_counter(crate::service::event_id::VISIT_VERSION)?;
        Ok(ClickHouseBackend {
            events: Mutex::new(events),
            visits: Mutex::new(visits),
            ..backend
        })
    }

    /// The instance half of the ids — drawn once and kept in the instance's
    /// own directory.
    ///
    /// **It is a file, not a row in the database**: ClickHouse is a *shared*
    /// store, and two instances writing to the same database must not mint
    /// the same id ⇒ ⇒ the half is per instance, and the file is what says
    /// which instance this is.
    fn largest_counter(&self, version: u8) -> Result<u64> {
        let low = crate::service::event_id::compose_version(version, self.instance, 0);
        let high = crate::service::event_id::compose_version(version, self.instance, crate::service::event_id::COUNTER_MAX);
        let column = if version == crate::service::event_id::VERSION {
            "event_id"
        } else {
            "visit_id"
        };
        let rows = self.rows(&format!(
            "SELECT max({column}) AS largest FROM website_event \
             WHERE {column} >= toUUID('{low}') AND {column} <= toUUID('{high}')"
        ))?;
        let Some(row) = rows.first() else {
            return Ok(0);
        };
        let Some(text) = row.get("largest").and_then(|value| value.as_str()) else {
            return Ok(0);
        };
        let Ok(id) = Uuid::parse_str(text) else {
            return Ok(0);
        };
        Ok(crate::service::event_id::counter_of(&id))
    }

    /// The next event id.
    fn next_event_id(&self) -> Uuid {
        let counter = {
            let mut state = self.events.lock().unwrap_or_else(|e| e.into_inner());
            let counter = *state;
            *state += 1;
            counter
        };
        crate::service::event_id::compose_version(crate::service::event_id::VERSION, self.instance, counter)
    }

    /// The next visit id.
    fn next_visit_id_minted(&self) -> Uuid {
        let counter = {
            let mut state = self.visits.lock().unwrap_or_else(|e| e.into_inner());
            let counter = *state;
            *state += 1;
            counter
        };
        crate::service::event_id::compose_version(crate::service::event_id::VISIT_VERSION, self.instance, counter)
    }

    /// Send a statement and hand back the body of the answer.
    ///
    /// **The database is in the address** — and a statement that makes the
    /// database cannot name it, because a database that is not there yet is
    /// what the server answers "not found" about.
    fn post(&self, body: &str) -> Result<String> {
        self.send(Some(&self.database), body)
    }

    /// **Send a statement, with or without a database.**
    fn send(&self, database: Option<&str>, body: &str) -> Result<String> {
        // **The timezone is UTC, and it is said on every request.**
        //
        // ⇒ ⇒ Our moments are the UTC wall-clock (see [`crate::service::schema`]), and
        // ClickHouse reads a moment and prints one in the **server's** timezone
        // ⇒ ⇒ a server in Asia/Shanghai would shift every moment by eight
        // hours ⇒ ⇒ the window would be the wrong eight hours, and the hour
        // of the time series would be the wrong hour.
        // ⇒ ⇒ **A delete that is not materialized yet must still be seen** —
        // ClickHouse's delete is a mutation, and a mutation is applied to the
        // parts at the next merge ⇒ ⇒ a report that ran in between would count
        // the rows that were just deleted ⇒ ⇒ `apply_mutations_on_fly` makes
        // the reader apply it right away.
        let mut url = format!(
            "{}/?output_format_json_quote_64bit_integers=0",
            self.url
        );
        if self.settings.session_timezone {
            url.push_str("&session_timezone=UTC");
        }
        if self.settings.mutations_on_fly {
            url.push_str("&apply_mutations_on_fly=1");
        }
        if let Some(database) = database {
            url.push_str(&format!("&database={database}"));
        }
        let mut request = self
            .agent()
            .post(&url)
            .header("Content-Type", "text/plain; charset=utf-8");
        if let Some(user) = &self.user {
            let token = base64_encode(format!("{user}:{}", self.password.as_deref().unwrap_or("")));
            request = request.header("Authorization", format!("Basic {token}"));
        }
        let mut answer = request
            .send(body)
            .with_context(|| format!("asking ClickHouse at {}", self.url))?;
        let status = answer.status().as_u16();
        let text = answer
            .body_mut()
            .read_to_string()
            .with_context(|| "reading ClickHouse's answer")?;
        // **The server's own words** — a statement it refused says why, and
        // the reason is in the body.
        if !(200..300).contains(&status) {
            anyhow::bail!("ClickHouse said: {}", text.trim());
        }
        Ok(text)
    }

    /// **The agent** — a status code that is not 2xx is an answer, not an
    /// error: the body says what the server refused and why.
    fn agent(&self) -> ureq::Agent {
        ureq::Agent::config_builder()
            .http_status_as_error(false)
            .build()
            .new_agent()
    }

    /// Run a statement that gives nothing back.
    fn execute(&self, statement: &str) -> Result<()> {
        if std::env::var("SUMIMI_CH_DEBUG").is_ok() {
            eprintln!("[ch] {statement}");
        }
        self.post(statement).map(|_| ())
    }

    /// Run a statement and read the rows back, as JSON.
    fn rows(&self, statement: &str) -> Result<Vec<Value>> {
        if std::env::var("SUMIMI_CH_DEBUG").is_ok() {
            eprintln!("[ch] {statement}");
        }
        let body = format!("{statement}\nFORMAT JSONEachRow");
        let text = self.post(&body)?;
        let mut out = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            out.push(
                serde_json::from_str(line)
                    .with_context(|| format!("reading ClickHouse's row: {line}"))?,
            );
        }
        Ok(out)
    }

    /// Run a statement of the shared layer and read the rows back.
    fn query(&self, statement: &Statement) -> Result<Vec<Value>> {
        self.rows(&bind(&statement.sql, &statement.values))
    }

    /// **The settings this server knows** — and the timezone it runs in.
    ///
    /// ⇒ ⇒ **A server that does not know a setting refuses the whole
    /// request** ⇒ ⇒ ⇒ ("unknown setting")⇒ ⇒ ⇒ ⇒ — and two of the ones we
    /// send are young ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn server_settings(&self) -> Result<Settings> {
        let rows = self.rows(
            "SELECT name FROM system.settings \
             WHERE name IN ('session_timezone', 'apply_mutations_on_fly')",
        )?;
        let mut settings = Settings::default();
        for row in &rows {
            match row.get("name").and_then(|value| value.as_str()) {
                Some("session_timezone") => settings.session_timezone = true,
                Some("apply_mutations_on_fly") => settings.mutations_on_fly = true,
                _ => {}
            }
        }
        // **The timezone** ⇒ ⇒ ⇒ — without the setting the session runs in
        // the server's own timezone ⇒ ⇒ ⇒ ⇒ and ours is UTC ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — so
        // a server that is not UTC and cannot be told is **a server whose
        // days are the wrong days** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        if !settings.session_timezone {
            let rows = self.rows("SELECT timezone() AS tz")?;
            let timezone = rows
                .first()
                .and_then(|row| row.get("tz"))
                .and_then(|value| value.as_str())
                .unwrap_or("UTC")
                .to_string();
            if timezone != "UTC" {
                anyhow::bail!(
                    "this ClickHouse runs in {timezone} and is too old to be told to use UTC — \
                     sumimi counts the days in UTC, and it needs ClickHouse 23.8 or newer for \
                     that"
                );
            }
        }
        Ok(settings)
    }

    /// **The version the server says it is** — the numbers the tables depend
    /// on.
    fn server_version(&self) -> Result<ServerVersion> {
        let rows = self.rows("SELECT version() AS v")?;
        let text = rows
            .first()
            .and_then(|row| row.get("v"))
            .and_then(|value| value.as_str())
            .unwrap_or_default()
            .to_string();
        // "22.11.6.44" ⇒ ⇒ ⇒ 22.11.6 (the fourth number is the build).
        let mut numbers = text.split('.').filter_map(|part| part.parse::<u32>().ok());
        Ok(ServerVersion {
            major: numbers.next().unwrap_or(0),
            minor: numbers.next().unwrap_or(0),
            patch: numbers.next().unwrap_or(0),
        })
    }

    /// Write a batch of rows into a table, in ClickHouse's JSON format.
    fn insert(&self, table: &str, rows: &[String]) -> Result<()> {
        if rows.is_empty() {
            return Ok(());
        }
        // **The statement and the rows go in the body** — the same request.
        let body = format!("INSERT INTO {table} FORMAT JSONEachRow\n{}", rows.join("\n"));
        self.post(&body).map(|_| ())
    }

    /// How many bytes the tables take on disk.
    ///
    /// ClickHouse counts the **parts** that are on the disk — the rows that
    /// have been merged and the ones that have not. It is the same measure as
    /// the file on disk of the other engines.
    pub fn size_bytes(&self) -> Result<u64> {
        let rows = self.rows(
            "SELECT sum(bytes_on_disk) AS bytes FROM system.parts \
             WHERE active AND database = currentDatabase()",
        )?;
        Ok(rows
            .first()
            .and_then(|row| row.get("bytes"))
            .and_then(|value| value.as_u64())
            .unwrap_or(0))
    }

    /// **Empty the tables** — the test owns the database, and a test that
    /// runs twice must not see the first run's rows.
    ///
    /// **The tables are dropped and made again**, not truncated: a truncate
    /// leaves the parts of the old rows behind, and a delete that follows
    /// then merges them away under the reader's feet.
    pub fn reset(&self) -> Result<()> {
        // **Every table** ⇒ ⇒ — the web's four and the telemetry's ten ⇒ ⇒
        // ⇒ — so a test that runs twice does not see the first run's rows ⇒
        // ⇒ ⇒ ⇒.
        for table in [
            "website_event",
            "revenue",
            "website",
            "uptime_check",
            "otel_resource",
            "otel_host",
            "otel_container",
            "otel_cloud",
            "otel_process",
            "otel_service",
            "otel_metric",
            "otel_log",
            "otel_span",
            "otel_profile",
        ] {
            self.execute(&format!("DROP TABLE IF EXISTS {table}"))?;
        }
        for statement in ddl() {
            self.execute(&statement)?;
        }
        Ok(())
    }
}

/// **The instance half, in a file of the instance's own directory.**
///
/// The file holds the half's twenty hex characters. It is drawn once and
/// never changes: the ids of this instance carry it, and the rows of another
/// instance carry that one's.
fn instance_half(dir: &Path) -> Result<u128> {
    let path = dir.join("event-id-instance");
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Some(half) = crate::service::event_id::instance_from_hex(text.trim()) {
            return Ok(half);
        }
    }
    let half = crate::service::event_id::pick_instance(&[]);
    std::fs::create_dir_all(dir)
        .with_context(|| format!("creating {}", dir.display()))?;
    std::fs::write(&path, crate::service::event_id::instance_hex(half))
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(half)
}

/// **Put the values into the statement.**
///
/// The shared statements number their placeholders; the engine that runs them
/// knows what each value is — a text, a moment, a number — so the marker is
/// replaced by the value, spelled the way ClickHouse reads it.
fn bind(sql: &str, values: &[Param]) -> String {
    let mut out = sql.to_string();
    for (index, value) in values.iter().enumerate() {
        out = out.replace(&format!("{{p{}}}", index + 1), &literal(value));
    }
    out
}

/// One value, as ClickHouse reads it.
fn literal(value: &Param) -> String {
    match value {
        Param::Text(text) => quote(text),
        Param::Int(number) => number.to_string(),
        Param::Small(number) => number.to_string(),
        Param::Float(number) => {
            let text = number.to_string();
            if text.contains('.') {
                text
            } else {
                format!("{text}.0")
            }
        }
        Param::Uuid(id) => format!("toUUID('{id}')"),
        Param::EventId(id) => format!("toUUID('{id}')"),
        Param::Time(moment) => format!(
            "toDateTime64('{}', 3)",
            moment.format("%Y-%m-%d %H:%M:%S%.3f")
        ),
        Param::Null => "NULL".to_string(),
    }
}

/// **A text, as ClickHouse reads it.**
///
/// **The backslash is an escape character in ClickHouse**, so it is doubled;
/// the quote is doubled as well.
fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("''"),
            _ => out.push(ch),
        }
    }
    out.push('\'');
    out
}

/// A row of ClickHouse, read by the name of its column.
pub struct ChRow<'a>(pub &'a Value);

impl crate::service::row::Row for ChRow<'_> {
    fn text(&self, name: &str) -> Result<Option<String>> {
        Ok(self.0.get(name).and_then(|value| match value {
            Value::String(text) => Some(text.clone()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        }))
    }
    fn int(&self, name: &str) -> Result<Option<i64>> {
        Ok(self.0.get(name).and_then(|value| match value {
            Value::Number(number) => number.as_i64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        }))
    }
    fn float(&self, name: &str) -> Result<Option<f64>> {
        Ok(self.0.get(name).and_then(|value| match value {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        }))
    }
    fn uuid(&self, name: &str) -> Result<Option<Uuid>> {
        Ok(self
            .0
            .get(name)
            .and_then(|value| value.as_str())
            .and_then(|text| Uuid::parse_str(text).ok()))
    }
    /// **The visitor's id — the eight bytes it is made of.**
    ///
    /// ClickHouse holds them as a number, so they go back the way they came:
    /// eight bytes, little-endian.
    fn blob(&self, name: &str) -> Result<Option<Vec<u8>>> {
        let Some(value) = self.0.get(name).and_then(|value| value.as_u64()) else {
            return Ok(None);
        };
        Ok(Some(value.to_le_bytes().to_vec()))
    }
    fn event_id(&self, name: &str) -> Result<Option<Uuid>> {
        self.uuid(name)
    }
    /// **A moment** — ClickHouse writes it as `2026-06-01 13:45:22.123`.
    fn time(&self, name: &str) -> Result<Option<NaiveDateTime>> {
        let Some(text) = self.0.get(name).and_then(|value| value.as_str()) else {
            return Ok(None);
        };
        Ok(parse_moment(text))
    }
    fn bool(&self, name: &str) -> Result<Option<bool>> {
        Ok(self.0.get(name).and_then(|value| value.as_bool()))
    }
    fn map_text(&self, name: &str) -> Result<Option<Vec<(String, String)>>> {
        Ok(self
            .0
            .get(name)
            .and_then(|value| value.as_object())
            .map(|entries| {
                entries
                    .iter()
                    .map(|(key, value)| {
                        (
                            key.clone(),
                            match value {
                                Value::String(text) => text.clone(),
                                other => other.to_string(),
                            },
                        )
                    })
                    .collect()
            }))
    }
    fn map_number(&self, name: &str) -> Result<Option<Vec<(String, f64)>>> {
        Ok(self
            .0
            .get(name)
            .and_then(|value| value.as_object())
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|(key, value)| {
                        value.as_f64().map(|number| (key.clone(), number))
                    })
                    .collect()
            }))
    }
    fn map_time(&self, name: &str) -> Result<Option<Vec<(String, NaiveDateTime)>>> {
        Ok(self
            .0
            .get(name)
            .and_then(|value| value.as_object())
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|(key, value)| {
                        value
                            .as_str()
                            .and_then(parse_moment)
                            .map(|moment| (key.clone(), moment))
                    })
                    .collect()
            }))
    }
}

/// **A moment, as ClickHouse writes it.**
fn parse_moment(text: &str) -> Option<NaiveDateTime> {
    NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S%.f")
        .ok()
        .or_else(|| NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").ok())
}

/// **A number, as JSON** — a whole one stays whole.
fn number(value: Option<f64>) -> Value {
    match value {
        Some(value) => serde_json::Number::from_f64(value)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        None => Value::Null,
    }
}

/// **A text, as JSON** — a missing one is null.
fn optional(value: &Option<String>) -> Value {
    match value {
        Some(value) => Value::String(value.clone()),
        None => Value::Null,
    }
}

/// **A moment, as JSON** — **a text, not a number**.
///
/// ⇒ ⇒ ClickHouse's JSON reader refuses a **float** for a `DateTime64` on the
/// older servers (`Cannot parse input: expected ',' before: '.0'` ⇒ ⇒ ⇒) ⇒ ⇒
/// ⇒ ⇒ — and a text is read by every version there is ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
/// ⇒ ⇒ **And the text says the microseconds** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — a number would
/// carry them in a float, and a float of that size has fifteen digits ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒.
/// **A moment, as a statement** — the text ClickHouse reads a `DateTime64`
/// from.
///
/// ⇒ ⇒ **And it is not the JSON's text** ⇒ ⇒ ⇒ — the JSON carries the moment
/// as a plain string (the old servers cannot read a float there) ⇒ ⇒ ⇒ ⇒ and
/// the statement needs the function that makes the type ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn moment_sql(value: NaiveDateTime) -> String {
    format!(
        "toDateTime64('{}', 3)",
        value.format("%Y-%m-%d %H:%M:%S%.3f")
    )
}

fn moment(value: Option<NaiveDateTime>) -> Value {
    match value {
        Some(value) => Value::String(
            value
                .format("%Y-%m-%d %H:%M:%S%.3f")
                .to_string(),
        ),
        None => Value::Null,
    }
}

/// **The visitor's id, as the number ClickHouse holds it in.**
///
/// **The eight bytes, little-endian** ⇒ ⇒ the same sixty-four bits.
fn visitor_number(bytes: &[u8]) -> u64 {
    let mut raw = [0u8; 8];
    let take = bytes.len().min(8);
    raw[..take].copy_from_slice(&bytes[..take]);
    u64::from_le_bytes(raw)
}

/// **The text map, as a JSON object** — ClickHouse reads a `Map` from one.
fn map_json(entries: &[(String, String)]) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.clone(), Value::String(value.clone()));
    }
    Value::Object(map)
}

/// **The number map, as a JSON object.**
fn map_number_json(entries: &[(String, f64)]) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.clone(), number(Some(*value)));
    }
    Value::Object(map)
}

/// **The date map, as a JSON object.**
fn map_date_json(entries: &[(String, NaiveDateTime)]) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.clone(), moment(Some(*value)));
    }
    Value::Object(map)
}

/// **The rows of the event table, in ClickHouse's JSON format**.
///
/// **It is public because the measurement uses it** — the private edition's
/// benchmark writes the same rows into the same table ⇒ ⇒ ⇒ and a copy of
/// this function there would be a copy that drifts ⇒ ⇒ ⇒ (it did: it wrote
/// the empty string where this writes null ⇒ ⇒ ⇒ and the two shapes cost
/// different amounts ⇒ ⇒ ⇒ see the storage's ledger) ✓.
pub fn event_rows(hits: &[Hit], event_ids: &[Uuid]) -> Vec<String> {
    let mut out = Vec::with_capacity(hits.len());
    for (hit, event_id) in hits.iter().zip(event_ids) {
        let visitor = crate::service::ua::visitor_bytes(&hit.visitor_id);
        let props = crate::service::props::Props::of(&hit.properties);
        // **The row is built by hand** — there are sixty columns, and the
        // macro that writes them out runs out of stack.
        let mut row = Map::new();
        row.insert("event_id".into(), Value::String(event_id.to_string()));
        row.insert("website_id".into(), Value::String(hit.website_id.clone()));
        row.insert("visit_id".into(), Value::String(hit.visit_id.to_string()));
        row.insert("session_id".into(), Value::from(visitor_number(&visitor)));
        row.insert("session_start".into(), moment(hit.session_start));
        row.insert("ip".into(), Value::String(hit.ip.clone()));
        row.insert("ip_prefix".into(), Value::String(hit.ip_prefix.clone()));
        row.insert("user_agent".into(), Value::String(hit.user_agent.clone()));
        row.insert("distinct_id".into(), optional(&hit.distinct_id));
        row.insert("created_at".into(), moment(Some(hit.created_at)));
        row.insert("url_path".into(), optional(&hit.url));
        row.insert("url_query".into(), optional(&hit.url_query));
        row.insert("page_title".into(), optional(&hit.title));
        row.insert("referrer_domain".into(), optional(&hit.referrer));
        row.insert("referrer_path".into(), optional(&hit.referrer_path));
        row.insert("referrer_query".into(), optional(&hit.referrer_query));
        row.insert("referrer_name".into(), optional(&hit.referrer_name));
        row.insert("hostname".into(), optional(&hit.hostname));
        row.insert("channel".into(), optional(&hit.channel));
        row.insert("browser".into(), optional(&hit.browser));
        row.insert("browser_version".into(), optional(&hit.browser_version));
        row.insert("os".into(), optional(&hit.os));
        row.insert("os_version".into(), optional(&hit.os_version));
        row.insert("device".into(), optional(&hit.device));
        row.insert("screen".into(), optional(&hit.screen));
        row.insert("language".into(), optional(&hit.language));
        row.insert("region".into(), optional(&hit.region));
        row.insert("subdivision".into(), optional(&hit.subdivision));
        row.insert("city".into(), optional(&hit.city));
        row.insert("latitude".into(), number(hit.latitude));
        row.insert("longitude".into(), number(hit.longitude));
        row.insert("utm_source".into(), optional(&hit.utm_source));
        row.insert("utm_medium".into(), optional(&hit.utm_medium));
        row.insert("utm_campaign".into(), optional(&hit.utm_campaign));
        row.insert("utm_content".into(), optional(&hit.utm_content));
        row.insert("utm_term".into(), optional(&hit.utm_term));
        row.insert("gclid".into(), optional(&hit.gclid));
        row.insert("fbclid".into(), optional(&hit.fbclid));
        row.insert("msclkid".into(), optional(&hit.msclkid));
        row.insert("ttclid".into(), optional(&hit.ttclid));
        row.insert("li_fat_id".into(), optional(&hit.lifatid));
        row.insert("twclid".into(), optional(&hit.twclid));
        row.insert("lcp".into(), number(hit.lcp));
        row.insert("inp".into(), number(hit.inp));
        row.insert("cls".into(), number(hit.cls));
        row.insert("fcp".into(), number(hit.fcp));
        row.insert("ttfb".into(), number(hit.ttfb));
        row.insert("event_type".into(), Value::String(hit.kind.as_str().to_string()));
        row.insert("event_name".into(), optional(&hit.name));
        row.insert("tag".into(), optional(&hit.tag));
        row.insert("ver".into(), optional(&hit.ver));
        row.insert("props_string".into(), map_json(&props.string));
        row.insert("props_number".into(), map_number_json(&props.number));
        row.insert("props_date".into(), map_date_json(&props.date));
        row.insert(
            "has_props".into(),
            Value::from(if props.is_empty() {
                crate::service::props::LEVEL_NONE
            } else {
                crate::service::props::LEVEL_EVENT
            }),
        );
        row.insert("props_mask".into(), Value::from(0));
        out.push(Value::Object(row).to_string());
    }
    out
}

/// **The rows of the revenue table, in ClickHouse's JSON format.**
fn revenue_rows(records: &[Revenue]) -> Vec<String> {
    let mut out = Vec::with_capacity(records.len());
    for (index, record) in records.iter().enumerate() {
        let row = serde_json::json!({
            "id": index as u64 + 1,
            "website_id": record.website_id,
            "visit_id": record.visit_id.map(|id| id.to_string()),
            "event_id": record.event_id,
            "event_name": record.event_name,
            "currency": record.currency,
            "revenue": record.revenue,
            "created_at": moment(Some(record.created_at)),
        });
        out.push(row.to_string());
    }
    out
}

/// **The rows of the uptime table, in ClickHouse's JSON format.**
fn uptime_rows(checks: &[crate::service::uptime::UptimeCheck]) -> Vec<String> {
    let mut out = Vec::with_capacity(checks.len());
    for check in checks {
        let row = serde_json::json!({
            "target_id": check.target_id,
            "url": check.url,
            "monitor_type": check.monitor_type,
            "checked_at": moment(Some(check.at)),
            "status": check.status as i64,
            "http_code": check.http_code.map(|code| code as u64),
            "transport_code": check.transport_code.map(|code| code as i64),
                        "latency_ms": check.latency_ms,
            "attempt_no": check.attempt_no as i64,
            "is_final": check.is_final,
            "error": check.error,
            "details": check.details,
            "network_ok": check.network_ok,
        });
        out.push(row.to_string());
    }
    out
}

/// **The number of a row's column.**
fn int_of(row: &Value, name: &str) -> i64 {
    row.get(name)
        .and_then(|value| match value {
            Value::Number(number) => number.as_i64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        })
        .unwrap_or(0)
}

/// **The number of a row's column, with a fraction.**
fn float_of(row: &Value, name: &str) -> f64 {
    row.get(name)
        .and_then(|value| match value {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.parse().ok(),
            _ => None,
        })
        .unwrap_or(0.0)
}

/// **The text of a row's column.**
fn text_of(row: &Value, name: &str) -> Option<String> {
    row.get(name).and_then(|value| match value {
        Value::String(text) => Some(text.clone()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    })
}

/// **A moment in nanoseconds, as ClickHouse reads it** — the text of the
/// moment, with all nine digits of the fraction.
///
/// ⇒ ⇒ **The number is not enough** ⇒ ⇒ — ClickHouse reads a number as
/// seconds and a fraction, and a double cannot hold a moment (nineteen
/// digits) ⇒ ⇒ ⇒ — so the text is written ⇒ ⇒ ⇒.
fn moment_of(nanos: i64) -> String {
    chrono::DateTime::from_timestamp_nanos(nanos)
        .format("%Y-%m-%d %H:%M:%S%.9f")
        .to_string()
}

impl Storage for ClickHouseBackend {
    fn backend(&self) -> &'static str {
        "clickhouse"
    }

    fn websites(&self) -> Result<Vec<Website>> {
        let rows = self.rows(
            "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings \
             FROM website FINAL ORDER BY created_at DESC",
        )?;
        rows.iter().map(website_of).collect()
    }

    fn website(&self, id: &str) -> Result<Option<Website>> {
        let rows = self.rows(&format!(
            "SELECT id, name, domain, created_at, updated_at, retention_days, region_header, settings \
             FROM website FINAL WHERE id = {}",
            quote(id)
        ))?;
        rows.first().map(website_of).transpose()
    }

    fn create_website(
        &self,
        name: &str,
        domain: Option<&str>,
        retention_days: i32,
        region_header: Option<&str>,
        org_id: &str,
    ) -> Result<Website> {
        let now = crate::service::db::now();
        let website = Website {
            id: Uuid::new_v4().to_string(),
            name: name.to_string(),
            domain: domain.map(|value| value.to_string()),
            created_at: now,
            updated_at: now,
            retention_days,
            region_header: region_header.map(|value| value.to_string()),
            settings: serde_json::Value::Null,
        };
        self.write_website(&website, org_id)?;
        Ok(website)
    }

    fn default_org(&self) -> String {
        // **A server backend has no folders** ⇒ ⇒ the org is a column, not a
        // place ⇒ ⇒ and the instance's own org is the placeholder.
        crate::service::db::NO_ORG.to_string()
    }

    fn set_website_org(&self, id: &str, org_id: &str) -> Result<bool> {
        let Some(mut website) = self.website(id)? else {
            return Ok(false);
        };
        // **The row is written again** — the table keeps the newest row of
        // each site, so the new one replaces the old.
        website.updated_at = crate::service::db::now();
        self.write_website(&website, org_id)?;
        Ok(true)
    }

    fn delete_org_data(&self, org_id: &str) -> Result<()> {
        // **A server backend has no folder** ⇒ ⇒ the org's data is its rows.
        let rows = self.rows(&format!(
            "SELECT id FROM website FINAL WHERE org_id = {}",
            quote(org_id)
        ))?;
        let sites: Vec<String> = rows
            .iter()
            .filter_map(|row| row.get("id").and_then(|value| value.as_str()))
            .map(|value| value.to_string())
            .collect();
        for site in sites {
            Storage::delete_website(self, &site)?;
        }
        Ok(())
    }

    fn update_website(&self, id: &str, patch: &WebsitePatch) -> Result<Website> {
        let Some(mut website) = self.website(id)? else {
            anyhow::bail!("there is no website with the id {id}");
        };
        if let Some(name) = &patch.name {
            website.name = name.clone();
        }
        if let Some(domain) = &patch.domain {
            // **The domain is trimmed and lowercased** — the same rule the
            // other engines keep, so the site is found by the same name
            // everywhere.
            let value = domain.trim().to_lowercase();
            website.domain = if value.is_empty() { None } else { Some(value) };
        }
        if let Some(days) = patch.retention_days {
            website.retention_days = days;
        }
        if let Some(header) = &patch.region_header {
            website.region_header = Some(header.clone());
        }
        if let Some(settings) = &patch.settings {
            website.settings = settings.clone();
        }
        website.updated_at = crate::service::db::now();
        // **The org stays the org's** — the row is written again, and the
        // column keeps the org the site belongs to.
        let org = self.website_org(id)?;
        self.write_website(&website, &org)?;
        Ok(website)
    }

    fn delete_website(&self, id: &str) -> Result<bool> {
        let existed = self.website(id)?.is_some();
        if existed {
            self.execute(&format!(
                // **And it is done before the answer** ⇒ ⇒ ⇒ — a ClickHouse
                // delete is a mutation ⇒ ⇒ ⇒ and a mutation that is not
                // applied yet is still counted ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
                "ALTER TABLE website DELETE WHERE id = {} SETTINGS mutations_sync = 2",
                quote(id)
            ))?;
        }
        Ok(existed)
    }

    fn summary(&self, query: &ReportQuery) -> Result<SummaryMetrics> {
        let rows = self.query(&crate::service::query::summary(query, &ChDialect))?;
        let (pageviews, visitors, visits) = match rows.first() {
            Some(row) => (
                int_of(row, "pageviews"),
                int_of(row, "visitors"),
                int_of(row, "visits"),
            ),
            None => (0, 0, 0),
        };
        let rows = self.query(&crate::service::query::summary_sessions(query, &ChDialect))?;
        let (bounces, visit_duration) = match rows.first() {
            Some(row) => (int_of(row, "bounces"), float_of(row, "average_duration")),
            None => (0, 0.0),
        };
        Ok(SummaryMetrics {
            pageviews,
            visitors,
            views: visits,
            bounces,
            visit_duration,
        })
    }

    fn summary_with_change(&self, query: &ReportQuery) -> Result<MetricsSummary> {
        let current = self.summary(query)?;
        let mut previous_query = query.clone();
        previous_query.range = query.range.previous();
        let previous = self.summary(&previous_query)?;
        Ok(MetricsSummary {
            pageviews: metric(current.pageviews, previous.pageviews as f64),
            visitors: metric(current.visitors, previous.visitors as f64),
            views: metric(current.views, previous.views as f64),
            bounces: metric(current.bounces, previous.bounces as f64),
            visit_duration: metric(current.visit_duration as i64, previous.visit_duration),
        })
    }

    fn breakdown(&self, query: &ReportQuery, dimension: Dimension) -> Result<Vec<BreakdownRow>> {
        let rows = self.query(&crate::service::query::breakdown(query, dimension, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::breakdown_row(&ChRow(row), dimension))
            .collect()
    }

    fn country_metrics(&self, query: &ReportQuery) -> Result<Vec<CountryMetrics>> {
        let rows = self.query(&crate::service::query::country_metrics(query, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::country_metrics_row(&ChRow(row)))
            .collect()
    }

    fn timeseries(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        let rows = self.query(&crate::service::query::timeseries(query, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::timeseries_row(&ChRow(row)))
            .collect()
    }

    fn events(&self, query: &ReportQuery) -> Result<Vec<BreakdownRow>> {
        let rows = self.query(&crate::service::query::events(query, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::events_row(&ChRow(row)))
            .collect()
    }

    fn query_strings(&self, query: &ReportQuery) -> Result<Vec<(String, i64)>> {
        let rows = self.query(&crate::service::query::query_strings(query, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::query_strings_row(&ChRow(row)))
            .collect()
    }

    fn event_log(&self, query: &ReportQuery) -> Result<Vec<EventRow>> {
        let rows = self.query(&crate::service::query::event_log(query, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::event_log_row(&ChRow(row)))
            .collect()
    }

    fn sessions(&self, query: &ReportQuery) -> Result<Vec<SessionRow>> {
        let events = self.recent_events(query, session_scan_limit(query.limit))?;
        Ok(group_sessions(
            &query.website_id,
            &events,
            query.limit.clamp(1, 1000),
            query.offset,
        ))
    }

    fn recent_events(&self, query: &ReportQuery, limit: i64) -> Result<Vec<SessionEvent>> {
        let rows = self.query(&crate::service::query::recent_events(query, limit, &ChDialect))?;
        rows.iter()
            .map(|row| crate::service::row::session_event_row(&ChRow(row)))
            .collect()
    }

    fn write_batch(&self, hits: &[Hit]) -> Result<()> {
        if hits.is_empty() {
            return Ok(());
        }
        let event_ids: Vec<Uuid> = hits.iter().map(|_| self.next_event_id()).collect();
        let rows = event_rows(hits, &event_ids);
        self.insert("website_event", &rows)
    }

    fn next_visit_id(&self) -> Uuid {
        self.next_visit_id_minted()
    }

    fn write_revenue(&self, records: &[Revenue]) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let rows = revenue_rows(records);
        self.insert("revenue", &rows)
    }

    fn revenue(&self, query: &ReportQuery) -> Result<Vec<Revenue>> {
        let rows = self.query(&crate::service::query::revenue(query, &ChDialect))?;
        rows.iter()
            .map(|row| {
                Ok(Revenue {
                    website_id: text_of(row, "website_id").unwrap_or_default(),
                    visit_id: text_of(row, "visit_id")
                        .and_then(|text| Uuid::parse_str(&text).ok()),
                    event_id: text_of(row, "event_id"),
                    event_name: text_of(row, "event_name"),
                    currency: text_of(row, "currency").unwrap_or_default(),
                    revenue: float_of(row, "revenue"),
                    created_at: row
                        .get("created_at")
                        .and_then(|value| value.as_str())
                        .and_then(parse_moment)
                        .unwrap_or_default(),
                })
            })
            .collect()
    }

    fn write_uptime_checks(&self, checks: &[crate::service::uptime::UptimeCheck]) -> Result<()> {
        if checks.is_empty() {
            return Ok(());
        }
        let rows = uptime_rows(checks);
        self.insert("uptime_check", &rows)
    }

fn write_otel(
        &self,
        org_id: &str,
        resources: &[crate::service::otel::OtelResource],
        logs: &[crate::service::otel::OtelLog],
        metrics: &[crate::service::otel::OtelMetric],
        spans: &[crate::service::otel::OtelSpan],
        profiles: &[crate::service::otel::OtelProfile],
    ) -> Result<()> {
        // **The org is a column here** ⇒ ⇒ — a server backend has no folders
        // ⇒ ⇒ ⇒.
        let mut rows: Vec<String> = Vec::new();
        for resource in resources {
            rows.push(
                serde_json::json!({
                    "resource_id": resource.resource_id,
                    "org_id": org_id,
                    "kind": resource.kind,
                    "schema_url": resource.schema_url,
                    "attrs_string": crate::service::otel::map_json(&resource.attributes.string),
                    "attrs_number": crate::service::otel::number_json(&resource.attributes.number),
                    "attrs_date": crate::service::otel::map_json(&resource.attributes.date),
                    "dropped_attributes_count": resource.dropped_attributes_count,
                })
                .to_string(),
            );
        }
        self.insert("otel_resource", &rows)?;

        let mut rows: Vec<String> = Vec::new();
        for log in logs {
            rows.push(
                serde_json::json!({
                    "resource_id": log.resource_id,
                    "org_id": org_id,
                    "scope_name": log.scope_name,
                    "scope_version": log.scope_version,
                    "timestamp": moment_of(log.timestamp),
                    "observed_timestamp": log.observed_timestamp.map(moment_of),
                    "severity_number": log.severity_number,
                    "severity_text": log.severity_text,
                    "body": log.body,
                    "trace_id": log.trace_id,
                    "span_id": log.span_id,
                    "flags": log.flags,
                    "attrs_string": crate::service::otel::map_json(&log.attributes.string),
                    "attrs_number": crate::service::otel::number_json(&log.attributes.number),
                    "attrs_date": crate::service::otel::map_json(&log.attributes.date),
                    "state": log.state,
                    "state_from": log.state_from,
                    "state_to": log.state_to,
                    "comment": log.comment,
                    "event_name": log.event_name,
                    "dropped_attributes_count": log.dropped_attributes_count,
                })
                .to_string(),
            );
        }
        self.insert("otel_log", &rows)?;

        let mut rows: Vec<String> = Vec::new();
        for metric in metrics {
            rows.push(
                serde_json::json!({
                    "resource_id": metric.resource_id,
                    "org_id": org_id,
                    "scope_name": metric.scope_name,
                    "scope_version": metric.scope_version,
                    "name": metric.name,
                    "kind": metric.kind,
                    "timestamp": moment_of(metric.timestamp),
                    "value": metric.value,
                    "unit": metric.unit,
                    "is_monotonic": metric.is_monotonic,
                    "count": metric.count,
                    "sum": metric.sum,
                    "min": metric.min,
                    "max": metric.max,
                    "bucket_counts": crate::service::otel::number_json(&metric.buckets),
                    "attrs_string": crate::service::otel::map_json(&metric.attributes.string),
                    "attrs_number": crate::service::otel::number_json(&metric.attributes.number),
                    "attrs_date": crate::service::otel::map_json(&metric.attributes.date),
                    "description": metric.description,
                    "aggregation_temporality": metric.aggregation_temporality,
                    "start_timestamp": metric.start_timestamp.map(moment_of),
                    "scale": metric.scale,
                    "zero_count": metric.zero_count,
                    "negative_buckets": crate::service::otel::number_json(&metric.negative_buckets),
                    "quantiles": crate::service::otel::number_json(&metric.quantiles),
                    "flags": metric.flags,
                    "exemplars": metric.exemplars,
                })
                .to_string(),
            );
        }
        self.insert("otel_metric", &rows)?;

        let mut rows: Vec<String> = Vec::new();
        for span in spans {
            rows.push(
                serde_json::json!({
                    "resource_id": span.resource_id,
                    "org_id": org_id,
                    "scope_name": span.scope_name,
                    "scope_version": span.scope_version,
                    "trace_id": span.trace_id,
                    "span_id": span.span_id,
                    "parent_span_id": span.parent_span_id,
                    "name": span.name,
                    "kind": span.kind,
                    "start_timestamp": moment_of(span.start_timestamp),
                    "end_timestamp": span.end_timestamp.map(moment_of),
                    "status_code": span.status_code,
                    "status_message": span.status_message,
                    "flags": span.flags,
                    "dropped_attributes_count": span.dropped_attributes_count,
                    "dropped_events_count": span.dropped_events_count,
                    "dropped_links_count": span.dropped_links_count,
                    "trace_state": span.trace_state,
                    "events": span.events,
                    "links": span.links,
                    "attrs_string": crate::service::otel::map_json(&span.attributes.string),
                    "attrs_number": crate::service::otel::number_json(&span.attributes.number),
                    "attrs_date": crate::service::otel::map_json(&span.attributes.date),
                })
                .to_string(),
            );
        }
        self.insert("otel_span", &rows)?;

        let mut rows: Vec<String> = Vec::new();
        for profile in profiles {
            rows.push(
                serde_json::json!({
                    "resource_id": profile.resource_id,
                    "org_id": org_id,
                    "scope_name": profile.scope_name,
                    "scope_version": profile.scope_version,
                    "profile_id": profile.profile_id,
                    "start_timestamp": moment_of(profile.start_timestamp),
                    "duration_nanos": profile.duration_nanos,
                    "period_type": profile.period_type,
                    "period": profile.period,
                    "comment": profile.comment,
                    "sample_type": profile.sample_type,
                    "sample": profile.sample,
                    "profile_tables": profile.profile_tables,
                    "original_payload_format": profile.original_payload_format,
                    "original_payload": profile.original_payload,
                    "dropped_attributes_count": profile.dropped_attributes_count,
                    "attrs_string": crate::service::otel::map_json(&profile.attributes.string),
                    "attrs_number": crate::service::otel::number_json(&profile.attributes.number),
                    "attrs_date": crate::service::otel::map_json(&profile.attributes.date),
                })
                .to_string(),
            );
        }
        self.insert("otel_profile", &rows)
    }

    fn otel_logs(&self, org_id: &str, limit: i64) -> Result<Vec<crate::service::otel::OtelLog>> {
        let limit = limit.clamp(1, 10_000);
        let rows = self.rows(&format!(
            "SELECT resource_id, scope_name, scope_version, \
                    toUnixTimestamp64Nano(timestamp) AS timestamp, \
                    toUnixTimestamp64Nano(observed_timestamp) AS observed_timestamp, \
                    severity_number, severity_text, body, trace_id, span_id, flags, \
                    attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment, \
                    event_name, dropped_attributes_count \
             FROM otel_log WHERE org_id = {org} ORDER BY timestamp DESC LIMIT {limit}",
            org = quote(org_id),
            limit = limit,
        ))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::log_from_value(row)?);
        }
        Ok(out)
    }

    fn otel_metrics(
        &self,
        org_id: &str,
        name: Option<&str>,
        limit: i64,
    ) -> Result<Vec<crate::service::otel::OtelMetric>> {
        let limit = limit.clamp(1, 10_000);
        let rows = match name {
            Some(name) => self.rows(&format!(
                "SELECT resource_id, scope_name, scope_version, name, kind, \
                        toUnixTimestamp64Nano(timestamp) AS timestamp, value, \
                        unit, is_monotonic, count, sum, min, max, bucket_counts, \
                        attrs_string, attrs_number, attrs_date, description, \
                        aggregation_temporality, \
                        toUnixTimestamp64Nano(start_timestamp) AS start_timestamp, \
                        scale, zero_count, negative_buckets, quantiles, flags, exemplars \
                 FROM otel_metric WHERE org_id = {org} AND name = {name} \
                 ORDER BY timestamp DESC LIMIT {limit}",
                org = quote(org_id),
                name = quote(name),
                limit = limit,
            ))?,
            None => self.rows(&format!(
                "SELECT resource_id, scope_name, scope_version, name, kind, \
                        toUnixTimestamp64Nano(timestamp) AS timestamp, value, \
                        unit, is_monotonic, count, sum, min, max, bucket_counts, \
                        attrs_string, attrs_number, attrs_date, description, \
                        aggregation_temporality, \
                        toUnixTimestamp64Nano(start_timestamp) AS start_timestamp, \
                        scale, zero_count, negative_buckets, quantiles, flags \
                 FROM otel_metric WHERE org_id = {org} ORDER BY timestamp DESC LIMIT {limit}",
                org = quote(org_id),
                limit = limit,
            ))?,
        };
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::metric_from_value(row)?);
        }
        Ok(out)
    }

    /// **The overview of a window of telemetry.**
    fn otel_overview(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<crate::service::otel::OtelOverview> {
        use crate::service::row::Row as _;
        let mut overview = crate::service::otel::OtelOverview::default();
        {
            let rows = self.query(&crate::service::query::otel_overview_resources(query, &ChDialect))?;
            for row in &rows {
                let row = ChRow(row);
                overview.resources.push(crate::service::otel::OtelResourceCount {
                    resource_id: row.text("resource_id")?.unwrap_or_default(),
                    logs: row.int("logs")?.unwrap_or(0),
                    errors: row.int("errors")?.unwrap_or(0),
                });
            }
        }
        {
            let rows = self.query(&crate::service::query::otel_overview_buckets(query, &ChDialect))?;
            for row in &rows {
                let row = ChRow(row);
                overview.buckets.push(crate::service::otel::OtelResourceBucket {
                    resource_id: row.text("resource_id")?.unwrap_or_default(),
                    bucket: crate::service::otel::OtelBucket {
                        at_nanos: row.int("at_nanos")?.unwrap_or(0),
                        logs: row.int("logs")?.unwrap_or(0),
                        errors: row.int("errors")?.unwrap_or(0),
                    },
                });
            }
        }
        {
            let rows = self.query(&crate::service::query::otel_overview_severity(query, &ChDialect))?;
            for row in &rows {
                let row = ChRow(row);
                overview.severities.push(crate::service::otel::OtelSeverityCount {
                    severity_number: row.int("severity_number")?.map(|number| number as i32),
                    severity_text: row.text("severity_text")?,
                    logs: row.int("logs")?.unwrap_or(0),
                });
            }
        }
        Ok(overview)
    }

    /// **The page of log records** — the newest first.
    fn otel_log_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelLog>> {
        let rows = self.query(&crate::service::query::otel_log_page(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::log_from_value(row)?);
        }
        Ok(out)
    }

    /// **The page of spans** — the chain of one trace, the earliest first.
    fn otel_span_page(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSpan>> {
        let rows = self.query(&crate::service::query::otel_span_page(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::span_from_value(row)?);
        }
        Ok(out)
    }

    /// **The page of profiles** — the newest first.
    fn otel_profiles(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelProfile>> {
        let rows = self.query(&crate::service::query::otel_profiles_page(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::profile_from_value(row)?);
        }
        Ok(out)
    }

    /// **The extent of the telemetry** — the first moment and the last.
    fn otel_extent(&self, query: &crate::service::otel::OtelQuery) -> Result<Option<(i64, i64)>> {
        let rows = self.query(&crate::service::query::otel_extent(query, &ChDialect))?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let start = row.get("start_nanos").and_then(|value| value.as_i64());
        let end = row.get("end_nanos").and_then(|value| value.as_i64());
        Ok(match (start, end) {
            (Some(start), Some(end)) => Some((start, end)),
            _ => None,
        })
    }

    /// **The rows of one metric's series.**
    fn otel_series(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelSeriesRow>> {
        use crate::service::row::Row as _;
        let rows = self.query(&crate::service::query::otel_metric_series(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let row = ChRow(row);
            out.push(crate::service::otel::OtelSeriesRow {
                at_nanos: row.int("at_nanos")?.unwrap_or(0),
                resource_id: row.text("resource_id")?.unwrap_or_default(),
                value: row.text("series_key")?.unwrap_or_default(),
                kind: row.text("kind")?,
                unit: row.text("unit")?,
                count: row.int("observations")?.unwrap_or(0),
                sum: row.float("total")?.unwrap_or(0.0),
                min: row.float("smallest")?.unwrap_or(0.0),
                max: row.float("largest")?.unwrap_or(0.0),
                exemplars: row.text("exemplars")?,
            });
        }
        Ok(out)
    }

    /// **The names of the metrics** — over the window.
    fn otel_metric_names(
        &self,
        query: &crate::service::otel::OtelQuery,
    ) -> Result<Vec<crate::service::otel::OtelMetricName>> {
        use crate::service::row::Row as _;
        let rows = self.query(&crate::service::query::otel_metric_names(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let row = ChRow(row);
            out.push(crate::service::otel::OtelMetricName {
                name: row.text("name")?.unwrap_or_default(),
                kind: row.text("kind")?,
                unit: row.text("unit")?,
                points: row.int("points")?.unwrap_or(0),
                resources: row.int("resources")?.unwrap_or(0),
            });
        }
        Ok(out)
    }

    /// **The facet of an attribute** — the values, and how many records carry
    /// each one.
    fn otel_facet(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelFacet>> {
        use crate::service::row::Row as _;
        let signal = query
            .facet_signal
            .unwrap_or(crate::service::otel_filter::Signal::Logs);
        let attribute = query.facet_attribute.clone().unwrap_or_default();
        let rows = self.query(&crate::service::query::otel_facet(query, signal, &attribute, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let row = ChRow(row);
            let value: String = row.text("value")?.unwrap_or_default();
            out.push(crate::service::otel::OtelFacet {
                value: crate::service::otel::facet_value(signal, &attribute, &value),
                records: row.int("records")?.unwrap_or(0),
            });
        }
        Ok(out)
    }

    /// **The traces of a window** — the chains, and what is known about each.
    fn otel_traces(&self, query: &crate::service::otel::OtelQuery) -> Result<Vec<crate::service::otel::OtelTrace>> {
        use crate::service::row::Row as _;
        let rows = self.query(&crate::service::query::otel_traces(query, &ChDialect))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let row = ChRow(row);
            out.push(crate::service::otel::OtelTrace {
                trace_id: row.text("trace_id")?.unwrap_or_default(),
                service: row.text("service")?.unwrap_or_default(),
                environment: row.text("environment")?.unwrap_or_default(),
                name: row.text("name")?.unwrap_or_default(),
                started: row.int("started")?.unwrap_or(0),
                ended: row.int("ended")?.unwrap_or(0),
                spans: row.int("spans")?.unwrap_or(0),
                errors: row.int("errors")?.unwrap_or(0),
            });
        }
        Ok(out)
    }

    fn otel_resources(&self, org_id: &str) -> Result<Vec<crate::service::otel::OtelResource>> {
        let rows = self.rows(&format!(
            "SELECT resource_id, kind, schema_url, attrs_string, attrs_number, attrs_date, \
             dropped_attributes_count \
             FROM otel_resource WHERE org_id = {org} ORDER BY resource_id",
            org = quote(org_id),
        ))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            out.push(crate::service::otel::resource_from_value(row)?);
        }
        Ok(out)
    }

    fn uptime_checks(
        &self,
        _org_id: &str,
        target_id: &str,
        since: i64,
        limit: i64,
    ) -> Result<Vec<crate::service::uptime::UptimeCheck>> {
        let limit = limit.clamp(1, 10_000);
        let statement = crate::service::query::Statement {
            sql: "SELECT target_id, url, monitor_type, checked_at, status, http_code, transport_code, \
                        latency_ms, attempt_no, is_final, error, details, network_ok
                  FROM uptime_check
                  WHERE target_id = {p1} AND checked_at >= toDateTime64({p2}, 3)
                  ORDER BY checked_at DESC LIMIT {p3}"
                .to_string(),
            values: vec![
                crate::service::query::Param::Text(target_id.to_string()),
                crate::service::query::Param::Int(since.max(0)),
                crate::service::query::Param::Int(limit),
            ],
        };
        let rows = self.query(&statement)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let row = ChRow(row);
            out.push(crate::service::uptime::check_from_row(&row)?);
        }
        Ok(out)
    }

    fn prune(&self, website: Option<&str>, default_days: i32) -> Result<(u64, u64)> {
        let now = crate::service::db::now();
        let rows = self.rows(&format!(
            "SELECT id, retention_days FROM website FINAL{}",
            match website {
                Some(id) => format!(" WHERE id = {}", quote(id)),
                None => String::new(),
            }
        ))?;
        let mut events = 0u64;
        let mut revenue = 0u64;
        for row in rows {
            let own = int_of(&row, "retention_days");
            // **The website's own window wins**; the instance's is what the
            // ones that say nothing follow.
            let days = if own > 0 { own } else { default_days as i64 };
            if days <= 0 {
                continue;
            }
            let id = text_of(&row, "id").unwrap_or_default();
            let cutoff = now - chrono::Duration::days(days);
            let (removed_events, removed_revenue) = self.delete_before_rows(&id, cutoff)?;
            events += removed_events;
            revenue += removed_revenue;
        }

        // **The uptime has no site of its own** ⇒ ⇒ its window is the
        // instance's ⇒ ⇒ (the checks live in the instance's schema, beside
        // the sites' bookkeeping) ⇒ ⇒ ⇒.
        if website.is_none() && default_days > 0 {
            let cutoff = moment_sql(now - chrono::Duration::days(default_days as i64));
            let rows = self.count(&format!("uptime_check WHERE checked_at < {cutoff}"))?;
            if rows > 0 {
                self.execute(&format!(
                    "ALTER TABLE uptime_check DELETE WHERE checked_at < {cutoff}"
                ))?;
            }
        }
        Ok((events, revenue))
    }

    fn delete_before(
        &self,
        before: NaiveDateTime,
        website: Option<&str>,
    ) -> Result<(u64, u64)> {
        match website {
            Some(id) => self.delete_before_rows(id, before),
            None => {
                let rows = self.rows("SELECT id FROM website FINAL")?;
                let mut events = 0u64;
                let mut revenue = 0u64;
                for row in rows {
                    let id = text_of(&row, "id").unwrap_or_default();
                    let (e, r) = self.delete_before_rows(&id, before)?;
                    events += e;
                    revenue += r;
                }
                Ok((events, revenue))
            }
        }
    }

    fn erase(&self, id: &str) -> Result<u64> {
        if self.website(id)?.is_none() {
            return Ok(0);
        }
        let events = self.count(&format!("website_event WHERE website_id = {}", quote(id)))?;
        let revenue = self.count(&format!("revenue WHERE website_id = {}", quote(id)))?;
        self.execute(&format!(
            "ALTER TABLE website_event DELETE WHERE website_id = {} SETTINGS mutations_sync = 2",
            quote(id)
        ))?;
        self.execute(&format!(
            "ALTER TABLE revenue DELETE WHERE website_id = {} SETTINGS mutations_sync = 2",
            quote(id)
        ))?;
        self.execute(&format!(
            "ALTER TABLE website DELETE WHERE id = {} SETTINGS mutations_sync = 2",
            quote(id)
        ))?;
        // **The site's own row counts too** — the same number the other
        // engines give: the events, the revenue and the site.
        Ok(events + revenue + 1)
    }

    fn stats(&self) -> Result<StorageStats> {
        let rows = self.rows("SELECT count() AS websites FROM website FINAL")?;
        let websites = rows.first().map(|row| int_of(row, "websites")).unwrap_or(0);
        Ok(StorageStats {
            backend: "clickhouse".to_string(),
            // **The server holds the memory, not the process** — the number
            // that says how much is in use is the server's own.
            memory_bytes: 0,
            memory_limit: "the server's own".to_string(),
            threads: 0,
            size_bytes: self.size_bytes()? as i64,
            websites,
        })
    }
}

impl crate::service::testing::DeepRead for ClickHouseBackend {
    /// Every row of a website, in insertion order.
    fn rows(&self, website_id: &str) -> Result<Vec<crate::service::testing::StoredRow>> {
        let statement = crate::service::query::event_rows(website_id, &ChDialect);
        let rows = self.query(&statement)?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let id = text_of(row, "event_id").unwrap_or_default();
            // **The properties are in the row** — the three map columns
            // beside it.
            let hit = crate::service::row::hit_row(&ChRow(row))?;
            out.push(crate::service::testing::StoredRow { id, hit });
        }
        Ok(out)
    }
}

impl ClickHouseBackend {
    /// **Write the site's row** — a ReplacingMergeTree keeps the newest one.
    /// **The org a site belongs to** — the row's own column.
    fn website_org(&self, id: &str) -> Result<String> {
        let rows = self.rows(&format!(
            "SELECT org_id FROM website FINAL WHERE id = {}",
            quote(id)
        ))?;
        Ok(rows
            .first()
            .and_then(|row| row.get("org_id").and_then(|value| value.as_str()))
            .unwrap_or_default()
            .to_string())
    }

    fn write_website(&self, website: &Website, org_id: &str) -> Result<()> {
        let row = serde_json::json!({
            "id": website.id,
            "name": website.name,
            "domain": website.domain,
            "created_at": moment(Some(website.created_at)),
            "updated_at": moment(Some(website.updated_at)),
            "retention_days": website.retention_days,
            "region_header": website.region_header,
            "settings": crate::service::settings::to_text(&website.settings),
            "org_id": org_id,
        });
        self.insert("website", &[row.to_string()])
    }

    /// **How many rows a condition holds.**
    fn count(&self, condition: &str) -> Result<u64> {
        let rows = self.rows(&format!("SELECT count() AS n FROM {condition}"))?;
        Ok(rows
            .first()
            .map(|row| int_of(row, "n"))
            .unwrap_or(0)
            .max(0) as u64)
    }

    /// **Delete the rows of a site that are older than a moment** — and say
    /// how many were removed.
    fn delete_before_rows(&self, id: &str, before: NaiveDateTime) -> Result<(u64, u64)> {
        let cutoff = moment_sql(before);
        let events = self.count(&format!(
            "website_event WHERE website_id = {} AND created_at < {cutoff}",
            quote(id)
        ))?;
        let revenue = self.count(&format!(
            "revenue WHERE website_id = {} AND created_at < {cutoff}",
            quote(id)
        ))?;
        if events > 0 {
            self.execute(&format!(
                "ALTER TABLE website_event DELETE WHERE website_id = {} AND created_at < {cutoff} \
                 SETTINGS mutations_sync = 2",
                quote(id)
            ))?;
        }
        if revenue > 0 {
            self.execute(&format!(
                "ALTER TABLE revenue DELETE WHERE website_id = {} AND created_at < {cutoff}",
                quote(id)
            ))?;
        }
        Ok((events, revenue))
    }
}

/// **The site's row, as a site.**
fn website_of(row: &Value) -> Result<Website> {
    Ok(Website {
        id: text_of(row, "id").unwrap_or_default(),
        name: text_of(row, "name").unwrap_or_default(),
        domain: text_of(row, "domain"),
        created_at: row
            .get("created_at")
            .and_then(|value| value.as_str())
            .and_then(parse_moment)
            .unwrap_or_default(),
        updated_at: row
            .get("updated_at")
            .and_then(|value| value.as_str())
            .and_then(parse_moment)
            .unwrap_or_default(),
        retention_days: int_of(row, "retention_days") as i32,
        region_header: text_of(row, "region_header"),
        settings: crate::service::settings::parse(text_of(row, "settings").as_deref()),
    })
}

/// **The change between two numbers**, as a percentage.
///
/// **A period with nothing in it is not a period to compare with** ⇒ ⇒ ⇒
/// (the change would read "+100%" ⇒ ⇒ ⇒ — as if the traffic had doubled ⇒
/// ⇒ ⇒ — when the truth is that there was no traffic before at all ⇒ ⇒ ⇒).
fn change(value: f64, previous: f64) -> Option<f64> {
    if previous == 0.0 {
        if value == 0.0 {
            Some(0.0)
        } else {
            None
        }
    } else {
        Some(((value - previous) / previous) * 100.0)
    }
}

/// **A metric with its period-over-period change.**
fn metric(value: i64, previous: f64) -> MetricValue {
    MetricValue {
        value,
        change: change(value as f64, previous),
    }
}

/// **Standard base64** — the header of the basic authentication.
///
/// **No external dependency**: the tree already has a decoder of its own (see
/// `crate::service::api::collect`), and this is its other half.
fn base64_encode(input: String) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let triple = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 63] as char
        } else {
            '='
        });
    }
    out
}
