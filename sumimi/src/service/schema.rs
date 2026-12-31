//! The schema — **one** list, three spellings.
//!
//! The columns of the tables are written down **once**, here, as what they
//! *hold*; each engine spells them in its own dialect ([`Types`]). The reason
//! is not tidiness: the columns **are** the 口径 — the shape of the data every
//! report reads — and a column that one engine has and the other does not is
//! a report that answers a different question on each of them.
//!
//! That is not a theory. When v10 added the visitor id and `session_start`, the
//! two engines of this repository were changed by hand and the third
//! (PostgreSQL, in the private repository) was missed: its reports were still
//! counting the visitors of v9 and were still anchoring the session's length
//! on the eight-byte id of v8 — SQL that does not even run against a UUID.
//!
//! ⇒ ⇒ So the list is the one place a column is added, and every engine's DDL
//! is **generated** from it. A column that exists in one engine exists in all
//! of them, and the column that a report reads is the column the report's
//! author wrote down.
//!
//! **The row id is the engine's own** ([`Kind::RowId`]): DuckDB counts the
//! rows in memory, SQLite uses the rowid, PostgreSQL uses a sequence. That is
//! an engine's business, not the application's — so the application does not
//! name it, and the engine spells it.

use std::fmt::Write as _;

/// What a column holds.
///
/// The kinds are **logical**: how an engine spells them is the engine's
/// business (see [`Types`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The engine's own row id — it counts the rows.
    RowId,
    /// **The event id** — 128 bits, our own (see [`crate::service::event_id`]).
    ///
    /// It is not the engine's row id: it is the same value in every
    /// engine, and it survives a move from one instance to another.
    EventId,
    /// Text.
    Text,
    /// A sixteen-byte id.
    Uuid,
    /// **A byte string** — the visitor's id, in the width it happens to have.
    ///
    /// It is a blob because its width is not fixed: ours is eight bytes, a
    /// row that came from Umami is sixteen, and the width is in the value.
    Blob,
    /// A whole number.
    Int,
    /// A small whole number — a count of days, a flag.
    Small,
    /// A number with a fraction.
    Real,
    /// A moment in time — microseconds since the epoch.
    Time,
    /// **A moment in time — nanoseconds since the epoch.**
    ///
    /// **The telemetry's kind, and not the web's** ⇒ ⇒ — the OpenTelemetry
    /// timestamps are nanoseconds ⇒ ⇒ and the web's are microseconds ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ So the two are **two kinds** ⇒ ⇒ and a table that wants
    /// nanoseconds says so ⇒ ⇒ — and the web's tables are not touched ⇒ ⇒ ⇒.
    TimeNano,
    /// **A flag** — yes or no.
    Bool,
    /// **A map** — a key and a value in one column.
    ///
    /// The key is text; the value is of the kind the map carries.
    ///
    /// **The properties of an event live in three of these** — one per type of
    /// value (see [`crate::service::props`]): the key and the value are in one place,
    /// and the value keeps its type.
    Map(MapValue),
}

/// The kind of value a **map** holds.
///
/// **The three kinds there are** — the same three the properties have: text,
/// a number, a date. A map holds one kind of value, so a map of another kind
/// is another column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapValue {
    /// Text.
    Text,
    /// A number with a fraction.
    Real,
    /// A moment in time.
    Time,
}

/// One column of a table.
#[derive(Debug, Clone, Copy)]
pub struct Column {
    /// The column's name — the same in every engine.
    pub name: &'static str,
    /// What it holds.
    pub kind: Kind,
    /// May it be null?
    pub nullable: bool,
    /// Is it the table's key?
    pub key: bool,
    /// The default value, spelled as SQL.
    pub default: Option<&'static str>,
}

impl Column {
    /// A column that may be null.
    pub const fn new(name: &'static str, kind: Kind) -> Self {
        Self {
            name,
            kind,
            nullable: true,
            key: false,
            default: None,
        }
    }

    /// A column that may not be null.
    pub const fn required(name: &'static str, kind: Kind) -> Self {
        Self {
            name,
            kind,
            nullable: false,
            key: false,
            default: None,
        }
    }

    /// A column that may not be null and has a default.
    pub const fn with_default(
        name: &'static str,
        kind: Kind,
        default: &'static str,
    ) -> Self {
        Self {
            name,
            kind,
            nullable: false,
            key: false,
            default: Some(default),
        }
    }

    /// The column is the table's key.
    pub const fn as_key(mut self) -> Self {
        self.key = true;
        self
    }
}

/// How an engine spells the kinds.
///
/// Every engine answers the same questions; only the spelling differs.
pub trait Types {
    /// The engine's own row id, with everything that goes with it
    /// (the counter, the key, the `NOT NULL`).
    fn row_id(&self) -> String;

    /// Text.
    fn text(&self) -> String;

    /// A sixteen-byte id.
    fn uuid(&self) -> String;

    /// **A byte string** — the visitor's id.
    fn blob(&self) -> String;

    /// **The event id** — sixteen bytes, our own layout.
    ///
    /// DuckDB and Postgres have a uuid type; SQLite has not, so the id
    /// goes in as sixteen raw bytes (a blob).
    fn event_id(&self) -> String;

    /// A whole number.
    fn int(&self) -> String;

    /// A small whole number.
    fn small(&self) -> String;

    /// A number with a fraction.
    fn real(&self) -> String;

    /// A moment in time.
    fn time(&self) -> String;

    /// **A moment in nanoseconds** — the telemetry's own.
    fn time_nano(&self) -> String;

    /// A flag — yes or no.
    fn bool(&self) -> String;

    /// **A map** — the key is text, the value is of the kind it is given.
    ///
    /// **The value's kind is the map's business** — the same way the other
    /// kinds are: DuckDB has a `MAP`, ClickHouse has a `Map`, and the two
    /// that have neither keep it as text.
    fn map(&self, value: MapValue) -> String;

    /// **The spelling of a column that may be null.**
    ///
    /// Most engines say it in the declaration — a column that may not be null
    /// carries `NOT NULL`, and one that may carries nothing. ClickHouse says
    /// it in the **type**: `Nullable(String)`.
    ///
    /// ⇒ ⇒ The default is the type as it is, so the engines that say it in
    /// the declaration need nothing here.
    fn nullable(&self, type_name: &str) -> String {
        type_name.to_string()
    }
}

/// One column, in the engine's spelling.
pub fn column_ddl(column: &Column, types: &dyn Types) -> String {
    // The row id is the engine's own: it says everything about itself.
    if column.kind == Kind::RowId {
        return format!("{} {}", column.name, types.row_id());
    }

    let mut out = String::new();
    let _ = write!(out, "{} ", column.name);
    let type_name = match column.kind {
        Kind::RowId => unreachable!("the row id is handled above"),
        Kind::Text => types.text(),
        Kind::Uuid => types.uuid(),
        Kind::Blob => types.blob(),
        Kind::EventId => types.event_id(),
        Kind::Int => types.int(),
        Kind::Small => types.small(),
        Kind::Real => types.real(),
        Kind::Time => types.time(),
        Kind::TimeNano => types.time_nano(),
        Kind::Bool => types.bool(),
        Kind::Map(value) => types.map(value),
    };
    // **A column that may be null says so in the engine's own way** — for
    // most engines that is nothing at all, and for ClickHouse it is the type.
    let type_name = if column.nullable {
        types.nullable(&type_name)
    } else {
        type_name
    };
    out.push_str(&type_name);

    if column.key {
        // A key is never null — that is what a key means.
        out.push_str(" PRIMARY KEY");
    } else {
        if !column.nullable {
            out.push_str(" NOT NULL");
        }
        if let Some(default) = column.default {
            let _ = write!(out, " DEFAULT {default}");
        }
    }

    out
}

/// The columns of a table, in the engine's spelling.
pub fn columns_ddl(columns: &[Column], types: &dyn Types) -> String {
    columns_ddl_with(columns, types, &[])
}

/// The columns of a table, in the engine's spelling, with **some of them
/// spelled differently**.
///
/// The measurement examples want the real schema with one column changed — the
/// identity's width, a primary key — and a string they can cut up cannot say
/// that: the cut stops matching the day the schema changes, and the example
/// then measures something else without saying so.
///
/// The override is the **whole** declaration of the column, so the engine's
/// own spelling of the rest of it does not get in the way.
pub fn columns_ddl_with(
    columns: &[Column],
    types: &dyn Types,
    overrides: &[(&str, &str)],
) -> String {
    let parts: Vec<String> = columns
        .iter()
        .map(|column| {
            match overrides.iter().find(|(name, _)| *name == column.name) {
                Some((_, declaration)) => (*declaration).to_string(),
                None => column_ddl(column, types),
            }
        })
        .collect();
    parts.join(", ")
}

/// The `CREATE TABLE` of one table.
pub fn table_ddl(table: &str, columns: &[Column], types: &dyn Types) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS {table} ({});",
        columns_ddl(columns, types)
    )
}

/// **The columns a table does not have yet** ⇒ ⇒ — the ones the list names
/// and the table does not ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **A file of an older shape keeps its rows** ⇒ ⇒ — the columns are
/// added to it ⇒ ⇒ (nothing is thrown away) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn missing_columns<'a>(existing: &[String], columns: &'a [Column]) -> Vec<&'a Column> {
    columns
        .iter()
        .filter(|column| !existing.iter().any(|name| name == column.name))
        .collect()
}

/// **The statement that adds a column** ⇒ ⇒ — the engine's own spelling ⇒
/// ⇒ ⇒.
pub fn add_column(table: &str, column: &Column, types: &dyn Types) -> String {
    format!("ALTER TABLE {table} ADD COLUMN {}", column_ddl(column, types))
}

/// The names of the columns, in order.
pub fn names(columns: &[Column]) -> Vec<&'static str> {
    columns.iter().map(|column| column.name).collect()
}

/// The columns of the `website_event` table — **the** list.
///
/// One row per page view (or custom event). The field set mirrors Umami's
/// `website_event` row for row. The row id is the engine's own; the two ids
/// are sixteen bytes (a UUID); the session's start is a fact, stored beside
/// the id.
///
/// **The names are Umami's** (since v12): the table is `website_event`, the
/// row id is `event_id`, the page is `url_path`, its title is `page_title`,
/// the referrer's host is `referrer_domain`, and the click id is `li_fat_id`.
/// ⇒ ⇒ A row that came from Umami sits in this table under the same names
/// ⇒ ⇒ ⇒ and the two tables can be read as one.
///
/// **The two ids are named the way Umami names them.** Umami's `session_id`
/// is the identity that spans many visits (their "session" is our visitor),
/// and their `visit_id` is one stretch of that identity's activity. Ours are
/// the same two things — the identity is our **visitor**, the stretch is our
/// **session** — so the columns are `session_id` and `visit_id`, and the two
/// tables can be read as one.
///
/// **What an id is made of is not in the table.** A column of UUIDs holds the
/// id whoever made it: ours are made by our rule (see [`crate::service::ua`]), and a
/// row that came from Umami carries the id Umami's rule made (see
/// [`crate::service::session`]). That is why the two can share the column — and why
/// the numbers of two datasets are only comparable within one of them.
pub const EVENT: &[Column] = &[
    Column::required("event_id", Kind::EventId),
    Column::required("website_id", Kind::Text),
    Column::required("visit_id", Kind::Uuid),
    Column::required("session_id", Kind::Blob),
    Column::new("session_start", Kind::Time),
    Column::with_default("ip", Kind::Text, "''"),
    Column::with_default("ip_prefix", Kind::Text, "''"),
    Column::with_default("user_agent", Kind::Text, "''"),
    Column::new("distinct_id", Kind::Text),
    Column::required("created_at", Kind::Time),
    Column::new("url_path", Kind::Text),
    Column::new("url_query", Kind::Text),
    Column::new("page_title", Kind::Text),
    Column::new("referrer_domain", Kind::Text),
    Column::new("referrer_path", Kind::Text),
    Column::new("referrer_query", Kind::Text),
    Column::new("referrer_name", Kind::Text),
    Column::new("hostname", Kind::Text),
    Column::new("channel", Kind::Text),
    Column::new("browser", Kind::Text),
    Column::new("browser_version", Kind::Text),
    Column::new("os", Kind::Text),
    Column::new("os_version", Kind::Text),
    Column::new("device", Kind::Text),
    Column::new("screen", Kind::Text),
    Column::new("language", Kind::Text),
    Column::new("region", Kind::Text),
    Column::new("subdivision", Kind::Text),
    Column::new("city", Kind::Text),
    Column::new("latitude", Kind::Real),
    Column::new("longitude", Kind::Real),
    Column::new("utm_source", Kind::Text),
    Column::new("utm_medium", Kind::Text),
    Column::new("utm_campaign", Kind::Text),
    Column::new("utm_content", Kind::Text),
    Column::new("utm_term", Kind::Text),
    Column::new("gclid", Kind::Text),
    Column::new("fbclid", Kind::Text),
    Column::new("msclkid", Kind::Text),
    Column::new("ttclid", Kind::Text),
    Column::new("li_fat_id", Kind::Text),
    Column::new("twclid", Kind::Text),
    Column::new("lcp", Kind::Real),
    Column::new("inp", Kind::Real),
    Column::new("cls", Kind::Real),
    Column::new("fcp", Kind::Real),
    Column::new("ttfb", Kind::Real),
    Column::new("event_type", Kind::Text),
    Column::new("event_name", Kind::Text),
    Column::new("tag", Kind::Text),
    Column::new("ver", Kind::Text),
    // **The properties, in the row** — three maps, one per type of value.
    //
    // The key and the value are in one place, and the value keeps its type:
    // a number can be compared as a number, a date as a date. The three
    // columns are here because the types are not the same — a map holds one
    // kind of value.
    //
    // **The columns come last** so that the field ids of the columns that
    // were here before do not move (see [`crate::service::cold`]).
    Column::new(crate::service::props::STRING, Kind::Map(MapValue::Text)),
    Column::new(crate::service::props::NUMBER, Kind::Map(MapValue::Real)),
    Column::new(crate::service::props::DATE, Kind::Map(MapValue::Time)),
    // **The flag: the row's properties, and the level they are at.**
    //
    // **The values**: 0 none · 1 event · 2 session · 3 visit (see
    // [`crate::service::props`]). A row has properties exactly when the value is not
    // zero.
    //
    // It is a small number, and it lets a report skip the rows that have
    // none before it looks at a map (measured: 76% of the rows are skipped).
    Column::with_default(crate::service::props::FLAG, Kind::Small, "0"),
    // **The mask: the site's own acceleration bits.** Empty for now.
    Column::with_default(crate::service::props::MASK, Kind::Small, "0"),
];

/// The columns of the `event_data` table — **the old shape**.
///
/// One row per property of an event: the key, the value, and the type of the
/// value. It is the shape Umami's property table has, minus the columns we
/// have no use for.
///
/// **This table is not made any more** — since v0.7.0 the properties are
/// **in the event row**, in three map columns (see [`EVENT`]). The list is
/// here for **one reason**: the migration reads the old table and carries the
/// rows into the maps, and then the table is dropped.
///
/// **The first six columns are the event's context.** They are here so that
/// the table answers a property report on its own — a report that filters by
/// a value and groups by the page or the event must not have to reach for the
/// fact table, because in a columnar engine without indexes that reach is a
/// hash join over the whole thing.
///
/// **They are constant within an event**, so they cost one entry per event
/// and not one per row — **as long as the rows of an event are written next
/// to each other** (see [`crate::service::reports`]). That is the whole reason the
/// write path groups them.
///
/// The value is in **three columns** (text, number, date) with a `data_type`
/// beside them, so a number can be compared as a number and a date as a date.
pub const EVENT_DATA: &[Column] = &[
    // The event it belongs to.
    Column::required("event_id", Kind::EventId),
    // The context: the site, the visitor, the page, the event, the moment.
    Column::required("website_id", Kind::Text),
    Column::required("session_id", Kind::Blob),
    Column::new("url_path", Kind::Text),
    Column::new("event_name", Kind::Text),
    Column::required("created_at", Kind::Time),
    // The property itself.
    Column::required("data_key", Kind::Text),
    Column::new("string_value", Kind::Text),
    Column::new("number_value", Kind::Real),
    Column::new("date_value", Kind::Time),
    Column::new("data_type", Kind::Text),
];

/// The columns of the `revenue` table.
///
/// The revenue is written by the site owner (imported from Carbon Ads,
/// AdSense, …), not by the tracker — so it is a table of its own.
///
/// **The row id stays `id`** — the `event_id` here is the **event's** id (the
/// one the revenue belongs to), not this row's.
pub const REVENUE: &[Column] = &[
    Column::required("id", Kind::RowId),
    Column::required("website_id", Kind::Text),
    Column::new("visit_id", Kind::Uuid),
    Column::new("event_id", Kind::EventId),
    Column::new("event_name", Kind::Text),
    Column::with_default("currency", Kind::Text, "'USD'"),
    Column::required("revenue", Kind::Real),
    Column::required("created_at", Kind::Time),
];

/// The columns of the `website` table.
pub const WEBSITE: &[Column] = &[
    Column::required("id", Kind::Text).as_key(),
    Column::required("name", Kind::Text),
    Column::new("domain", Kind::Text),
    Column::required("created_at", Kind::Time),
    Column::required("updated_at", Kind::Time),
    Column::with_default("retention_days", Kind::Small, "0"),
    Column::new("region_header", Kind::Text),
    // **The site's own switches** — a JSON object (see [`crate::service::settings`]).
    // Nothing in it means "inherit the instance's default".
    Column::new("settings", Kind::Text),
    // **The org the site belongs to** — the tenant.
    //
    // **The ownership is the control plane's business** (the `website_org`
    // table in [`crate::service::instance`]) ⇒ ⇒ this column is the **placement**: which
    // of the orgs' folders the site's facts live in. The control plane is the
    // authority; the server writes this column from it at every start, so the
    // two cannot drift.
    //
    // **It is empty only for a site that has no org yet** — and such a site
    // is in nobody's folder.
    Column::new("org_id", Kind::Text),
];

// **The telemetry family** — the tables of the OpenTelemetry data.
//
// **The names are OTel's** ⇒ ⇒ — the resource attributes, the metric kinds,
// the log record's fields ⇒ ⇒ — and the columns are **snake_case** of those
// names ⇒ ⇒ (`host.name` is the column `host_name`) ⇒ ⇒ ⇒.
//
// **The prefix is the classification** ⇒ ⇒ — `otel_` says "this is the
// telemetry's", and the web's tables say `wa_` ⇒ ⇒ ⇒.
//
// **The timestamps are nanoseconds** ⇒ ⇒ — OTel's own unit ⇒ ⇒ — and the web's
// are microseconds ⇒ ⇒ ⇒, so the two are two kinds (`Kind::TimeNano`) ⇒ ⇒ ⇒.
// ⇒ ⇒ The web's tables are not touched ⇒ ⇒ ⇒.
// --------------------------------------------------------------------------------------
// The resources
// --------------------------------------------------------------------------------------

/// **The resource** — the thing the telemetry is about.
///
/// **One row per distinct resource** ⇒ ⇒ — the attributes are its identity
/// ⇒ ⇒ and the id is their hash ⇒ ⇒ ⇒.
///
/// **The attributes are in three maps** ⇒ ⇒ — the same model the web's
/// properties have (see [`crate::service::props`]) ⇒ ⇒, because it is the same model:
/// **the fields are an open set and the columns are a closed set** ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ The key of a map is the **dotted name** the attribute came with
/// (`service.name`) ⇒ ⇒ — the name OTel and the semantic conventions use
/// ⇒ ⇒ ⇒.
pub const OTEL_RESOURCE: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    // **The org the resource belongs to** — the tenant.
    //
    // **The engines that have no folders keep it in a column** ⇒ ⇒ (the
    // engine with folders has it in the file's name ⇒ ⇒) ⇒ ⇒ ⇒.
    Column::new("org_id", Kind::Text),
    // **The kind of the resource** — `host` · `container` · `cloud` ·
    // `process` · `service` · `agent` · `other`.  It says which of the kind
    // tables the resource's well-known attributes are in (see [`OTEL_HOST`]
    // and its friends).
    Column::new("kind", Kind::Text),
    // **What the exporter dropped** ⇒ ⇒ — the attributes of the resource
    // that did not make it ⇒ ⇒ ⇒ — and it is the only sign that the
    // resource is not whole ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("dropped_attributes_count", Kind::Int),
    // The schema url the resource came with.
    Column::new("schema_url", Kind::Text),
    Column::new("attrs_string", Kind::Map(MapValue::Text)),
    Column::new("attrs_number", Kind::Map(MapValue::Real)),
    Column::new("attrs_date", Kind::Map(MapValue::Time)),
];

    // **The host resource** — the well-known attributes of a host, typed.
    //
    // **The columns are the semantic conventions'** ⇒ ⇒ (`host.id`, `host.name`,
    // `host.type`, `host.arch`, `host.os.name`, `host.os.type`,
    // `host.os.version`, `host.image.id`, `host.image.name`,
    // `host.image.version`) ⇒ ⇒ — in snake_case ⇒ ⇒ ⇒.
    //
    // **They are a projection, not the truth** ⇒ ⇒ — the truth is the resource's
    // attributes, in the maps ⇒ ⇒; these are the ones a query filters on ⇒ ⇒ ⇒.
pub const OTEL_HOST: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    Column::new("host_id", Kind::Text),
    Column::new("host_name", Kind::Text),
    Column::new("host_type", Kind::Text),
    Column::new("host_arch", Kind::Text),
    Column::new("host_os_name", Kind::Text),
    Column::new("host_os_type", Kind::Text),
    Column::new("host_os_version", Kind::Text),
    Column::new("host_image_id", Kind::Text),
    Column::new("host_image_name", Kind::Text),
    Column::new("host_image_version", Kind::Text),
];

    // **The container resource** — the semantic conventions' container
    // attributes, typed.
pub const OTEL_CONTAINER: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    Column::new("container_id", Kind::Text),
    Column::new("container_name", Kind::Text),
    Column::new("container_image_name", Kind::Text),
    Column::new("container_image_id", Kind::Text),
    Column::new("container_image_tags", Kind::Text),
    Column::new("container_runtime", Kind::Text),
];

    // **The cloud resource** — the semantic conventions' cloud attributes, typed.
pub const OTEL_CLOUD: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    Column::new("cloud_provider", Kind::Text),
    Column::new("cloud_account_id", Kind::Text),
    Column::new("cloud_region", Kind::Text),
    Column::new("cloud_availability_zone", Kind::Text),
    Column::new("cloud_platform", Kind::Text),
];

    // **The process resource** — the semantic conventions' process attributes,
    // typed.
pub const OTEL_PROCESS: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    Column::new("process_pid", Kind::Small),
    Column::new("process_executable_name", Kind::Text),
    Column::new("process_executable_path", Kind::Text),
    Column::new("process_command_line", Kind::Text),
    Column::new("process_command_args", Kind::Text),
    Column::new("process_owner", Kind::Text),
    Column::new("process_runtime_name", Kind::Text),
    Column::new("process_runtime_version", Kind::Text),
];

    // **The service resource** — the semantic conventions' service attributes,
    // typed.
    //
    // **The agent is a service too** ⇒ ⇒ — so it is not a kind of its own
    // ⇒ ⇒ ⇒.
pub const OTEL_SERVICE: &[Column] = &[
    Column::required("resource_id", Kind::Text).as_key(),
    Column::new("service_name", Kind::Text),
    Column::new("service_namespace", Kind::Text),
    Column::new("service_instance_id", Kind::Text),
    Column::new("service_version", Kind::Text),
];

// --------------------------------------------------------------------------------------
// The signals
// --------------------------------------------------------------------------------------

    // **A metric point** — one measurement, at one moment.
    //
    // **The kinds are OTel's** ⇒ ⇒ — `gauge` · `sum` · `histogram` ·
    // `exponential_histogram` · `summary` ⇒ ⇒ — and the columns of the kinds that
    // carry more than a value are here too ⇒ ⇒ (`count` · `sum` · `min` · `max` ·
    // the buckets) ⇒ ⇒ ⇒.
    //
    // **A sum's monotonicity is a column** ⇒ ⇒ (`is_monotonic`) ⇒ ⇒ — it is the
    // difference between a counter and a gauge, and a query has to know it
    // ⇒ ⇒ ⇒.
pub const OTEL_METRIC: &[Column] = &[
    // The resource the point is about.
    Column::required("resource_id", Kind::Text),
    // **The org the point belongs to** — the tenant.
    Column::new("org_id", Kind::Text),
    // The scope that made it — the instrumentation's name and version.
    Column::new("scope_name", Kind::Text),
    Column::new("scope_version", Kind::Text),
    // **The metric's name** — `http.server.duration` and the like.
    Column::required("name", Kind::Text),
    // The kind of the point.
    Column::new("kind", Kind::Text),
    // **When it was measured** — nanoseconds, OTel's own unit.
    Column::required("timestamp", Kind::TimeNano),
    // The value — the gauge's, the sum's, the summary's last value.
    Column::new("value", Kind::Real),
    // The unit — `ms`, `By`, and the like.
    Column::new("unit", Kind::Text),
    // **A sum that only goes up** — the counter's own flag.
    Column::new("is_monotonic", Kind::Bool),
    // The histogram's and the summary's count of the values.
    Column::new("count", Kind::Int),
    // The histogram's and the summary's sum of the values.
    Column::new("sum", Kind::Real),
    Column::new("min", Kind::Real),
    Column::new("max", Kind::Real),
    // **The histogram's buckets** — the bound, and how many values fell in
    // it.  The key is the bound as text: the bounds are not round numbers and
    // a map's key is text.
    Column::new("bucket_counts", Kind::Map(MapValue::Real)),
    // **The metric's own description** ⇒ ⇒ — the standard gives every
    // metric one ⇒ ⇒ ⇒ — and it says what the number is for ⇒ ⇒ ⇒.
    Column::new("description", Kind::Text),
    // **The temporality** ⇒ ⇒ — `delta` or `cumulative` ⇒ ⇒ ⇒ — and without
    // it a delta point and a cumulative point look the same ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("aggregation_temporality", Kind::Text),
    // **The point's window** ⇒ ⇒ — when the interval it counts began ⇒ ⇒
    // ⇒ — and it is what says whether a gap is a gap or a reset ⇒ ⇒ ⇒.
    Column::new("start_timestamp", Kind::TimeNano),
    // **The exponential histogram's scale** ⇒ ⇒ — its buckets are powers
    // of it ⇒ ⇒ ⇒ — and without it the bucket boundaries cannot be made ⇒
    // ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("scale", Kind::Small),
    // **The zeroes** ⇒ ⇒ — the values that fell into the bucket around zero
    // ⇒ ⇒ ⇒ — and they are not in the buckets ⇒ ⇒ ⇒.
    Column::new("zero_count", Kind::Int),
    // **The negative buckets** ⇒ ⇒ — the positive ones are in the map with
    // the others ⇒ ⇒ ⇒ — and the negative ones have their own ⇒ ⇒ ⇒.
    Column::new("negative_buckets", Kind::Map(MapValue::Real)),
    // **The summary's quantiles** ⇒ ⇒ — where they are and what they are
    // ⇒ ⇒ ⇒ — and a summary without them is two numbers ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒
    // ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("quantiles", Kind::Map(MapValue::Real)),
    // **The point's flags** ⇒ ⇒ — the first bit says the value was not
    // recorded ⇒ ⇒ ⇒ — and a point without a value says nothing about its
    // own absence ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("flags", Kind::Small),
    // **The exemplars** ⇒ ⇒ — the traces the point stands for ⇒ ⇒ ⇒ — and
    // they are **the one link between a metric and a trace** ⇒ ⇒ ⇒ ⇒ ⇒
    // **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("exemplars", Kind::Text),
    // The point's own attributes — the three maps, as everywhere else.
    Column::new("attrs_string", Kind::Map(MapValue::Text)),
    Column::new("attrs_number", Kind::Map(MapValue::Real)),
    Column::new("attrs_date", Kind::Map(MapValue::Time)),
];

    // **A log record** — OTel's own log data model.
    //
    // **The fields are OTel's** ⇒ ⇒ — `timeUnixNano` · `observedTimeUnixNano` ·
    // `severityNumber` · `severityText` · `body` · `traceId` · `spanId` · `flags`
    // ⇒ ⇒ — and the attributes are in the three maps ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **And the state machine's bones and its skin are here too** ⇒ ⇒ —
    // `state` · `state_from` · `state_to` are the **bones** (what the record says
    // happened) and `comment` is the **skin** (what a person says about it)
    // ⇒ ⇒ ⇒. ⇒ ⇒ A log record **is** a commented state machine snapshot ⇒ ⇒ ⇒.
pub const OTEL_LOG: &[Column] = &[
    // The resource the record is about.
    Column::required("resource_id", Kind::Text),
    // **The org the record belongs to** — the tenant.
    Column::new("org_id", Kind::Text),
    // The scope that wrote it — the instrumentation's name and version.
    Column::new("scope_name", Kind::Text),
    Column::new("scope_version", Kind::Text),
    // **When it happened** — nanoseconds, OTel's own unit.
    Column::required("timestamp", Kind::TimeNano),
    // **When it was observed** — the two are not the same moment.
    Column::new("observed_timestamp", Kind::TimeNano),
    // **How bad it is** — the severity number, and the severity's text.
    Column::new("severity_number", Kind::Small),
    Column::new("severity_text", Kind::Text),
    // The record's body.
    Column::new("body", Kind::Text),
    // **The trace and the span** — the hex forms of OTel's sixteen and eight
    // bytes.
    Column::new("trace_id", Kind::Text),
    Column::new("span_id", Kind::Text),
    // The record's flags.
    Column::new("flags", Kind::Small),
    // The record's own attributes — the three maps, as everywhere else.
    Column::new("attrs_string", Kind::Map(MapValue::Text)),
    Column::new("attrs_number", Kind::Map(MapValue::Real)),
    Column::new("attrs_date", Kind::Map(MapValue::Time)),
    // **The event's name** ⇒ ⇒ — the standard gives a record one ⇒ ⇒ (it is
    // what the record is *about*, beside its body) ⇒ ⇒ ⇒ — and it is not the
    // same thing as the body ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("event_name", Kind::Text),
    // **What the exporter dropped** ⇒ ⇒ — and it is the only sign that the
    // data is not whole ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    Column::new("dropped_attributes_count", Kind::Int),
    // **The bones** — the state the record is about, and the two it came from
    // and went to.  **The skin** — what a person says about it.
    Column::new("state", Kind::Text),
    Column::new("state_from", Kind::Text),
    Column::new("state_to", Kind::Text),
    Column::new("comment", Kind::Text),
];

    // **A span** — OTel's own trace data model.
    //
    // **A span is a fact, not an index** ⇒ ⇒ — it is what the
    // instrumentation emitted, on its own, with or without a log record
    // ⇒ ⇒ ⇒ — and it is the only place a duration lives ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **The fields are OTel's** ⇒ ⇒ — `traceId` · `spanId` ·
    // `parentSpanId` · `name` · `kind` · `startTimeUnixNano` ·
    // `endTimeUnixNano` · `status` · `flags` ⇒ ⇒ — and the attributes are in
    // the three maps ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **There is no key column** ⇒ ⇒ — the same reason the log table has
    // none ⇒ ⇒ — the table is read as a filtered scan and a key would cost an
    // index over millions of rows ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub const OTEL_SPAN: &[Column] = &[
        // The resource the span is about.
        Column::required("resource_id", Kind::Text),
        // **The org the span belongs to** — the tenant.
        Column::new("org_id", Kind::Text),
        // The scope that made it — the instrumentation's name and version.
        Column::new("scope_name", Kind::Text),
        Column::new("scope_version", Kind::Text),
        // **The trace it belongs to** — the hex of OTel's sixteen bytes.
        Column::required("trace_id", Kind::Text),
        // **The span's own id** — the hex of OTel's eight bytes.
        Column::required("span_id", Kind::Text),
        // **The span it came from** — the hex of eight bytes, and empty for
        // the span at the top of the trace.
        Column::new("parent_span_id", Kind::Text),
        // **The operation** — `POST /checkout` and the like.
        Column::required("name", Kind::Text),
        // **The kind of the span** — OTel's own: `internal` · `server` ·
        // `client` · `producer` · `consumer` ⇒ ⇒ — and the kind is what makes
        // a call chain a call chain ⇒ ⇒ ⇒.
        Column::new("kind", Kind::Text),
        // **When it began** — nanoseconds, OTel's own unit.
        Column::required("start_timestamp", Kind::TimeNano),
        // **When it ended** — and it may not have ended yet.
        Column::new("end_timestamp", Kind::TimeNano),
        // **The status** — OTel's own numbers: `0` unset · `1` ok · `2` error
        // ⇒ ⇒ — and the error's own message ⇒ ⇒ ⇒.
        Column::new("status_code", Kind::Small),
        Column::new("status_message", Kind::Text),
        // The span's flags.
        Column::new("flags", Kind::Small),
        // **What the exporter dropped** — OTel counts what it could not send
        // ⇒ ⇒ — and the counts are the only sign that the data is not whole
        // ⇒ ⇒ ⇒.
        Column::new("dropped_attributes_count", Kind::Int),
        Column::new("dropped_events_count", Kind::Int),
        Column::new("dropped_links_count", Kind::Int),
        // **The trace's state** — the vendor's own baggage of the trace.
        Column::new("trace_state", Kind::Text),
        // **The span's events** — the things that happened inside it ⇒ ⇒ —
        // and its **links** — the other spans it points at ⇒ ⇒ ⇒. ⇒ ⇒ They
        // are kept as they came, as JSON ⇒ ⇒ — they are facts of the span and
        // not rows of their own ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        Column::new("events", Kind::Text),
        Column::new("links", Kind::Text),
        // The span's own attributes — the three maps, as everywhere else.
        Column::new("attrs_string", Kind::Map(MapValue::Text)),
        Column::new("attrs_number", Kind::Map(MapValue::Real)),
        Column::new("attrs_date", Kind::Map(MapValue::Time)),
    ];

    // **A profile** — OTel's own profile data model.
    //
    // **A profile is a fact of its own** ⇒ ⇒ — it is what the profiler took,
    // on its own, with or without a span ⇒ ⇒ ⇒ — and it is the only place a
    // profile's duration lives ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **The fields are OTel's** ⇒ ⇒ — `profileId` · `timeNanos` ·
    // `durationNanos` · `periodType` · `period` · `comment` · `sampleType` ·
    // `sample` · `attributes` · `droppedAttributesCount` ·
    // `originalPayloadFormat` · `originalPayload` ⇒ ⇒ — and the attributes
    // are in the three maps ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **There is no key column** ⇒ ⇒ — the same reason the log table and
    // the span table have none ⇒ ⇒ — the table is read as a filtered scan
    // and a key would cost an index over millions of rows ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒
    // ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **The samples are one column of JSON** ⇒ ⇒ — they are the bulky
    // part of a profile ⇒ ⇒ ⇒ — and they are facts of the profile and not
    // rows of their own ⇒ ⇒ ⇒ (the same rule the span's events and links
    // follow) ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    pub const OTEL_PROFILE: &[Column] = &[
        // The resource the profile is about.
        Column::required("resource_id", Kind::Text),
        // **The org the profile belongs to** — the tenant.
        Column::new("org_id", Kind::Text),
        // The scope that took it — the instrumentation's name and version.
        Column::new("scope_name", Kind::Text),
        Column::new("scope_version", Kind::Text),
        // **The profile's own id** — the hex of OTel's sixteen bytes.
        Column::required("profile_id", Kind::Text),
        // **When the profile was taken** — nanoseconds, OTel's own unit.
        //
        // ⇒ ⇒ OTel calls it `timeNanos` ⇒ ⇒ — the moment the collection
        // happened ⇒ ⇒ ⇒ — and it is the start of the profile's window ⇒ ⇒
        // ⇒.
        Column::required("start_timestamp", Kind::TimeNano),
        // **How long the profile covers** — nanoseconds.
        Column::new("duration_nanos", Kind::Int),
        // **The kind of the events between the samples** ⇒ ⇒ — the type and
        // the unit it points at, made whole ⇒ ⇒ ⇒.
        Column::new("period_type", Kind::Text),
        // **How many events there are between the samples** ⇒ ⇒ ⇒.
        Column::new("period", Kind::Int),
        // **The comments of the profile** ⇒ ⇒ — the strings they point at,
        // as JSON ⇒ ⇒ ⇒.
        Column::new("comment", Kind::Text),
        // **The kinds of the samples** ⇒ ⇒ — as JSON ⇒ ⇒ ⇒.
        Column::new("sample_type", Kind::Text),
        // **The samples of the profile** ⇒ ⇒ — as JSON ⇒ ⇒ ⇒.
        Column::new("sample", Kind::Text),
        // **The tables of the profile** ⇒ ⇒ — the dictionary the samples
        // point into by index ⇒ ⇒ ⇒ — and without them the samples say
        // nothing ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        Column::new("profile_tables", Kind::Text),
        // **The format of the payload the producer sent** ⇒ ⇒ — `pprof`,
        // `jfr` and the like ⇒ ⇒ ⇒.
        Column::new("original_payload_format", Kind::Text),
        // **The payload the producer sent** ⇒ ⇒ — the bytes as they came
        // ⇒ ⇒ ⇒.
        Column::new("original_payload", Kind::Text),
        // **What the exporter dropped** ⇒ ⇒ ⇒.
        Column::new("dropped_attributes_count", Kind::Int),
        // The profile's own attributes — the three maps, as everywhere else.
        Column::new("attrs_string", Kind::Map(MapValue::Text)),
        Column::new("attrs_number", Kind::Map(MapValue::Real)),
        Column::new("attrs_date", Kind::Map(MapValue::Time)),
    ];

    // The columns of the `meta` table.
pub const META: &[Column] = &[
    Column::required("key", Kind::Text).as_key(),
    Column::new("value", Kind::Text),
];

/// The columns of the `uptime_check` table.
///
/// **The checks of the watched servers** — the uptime's own time series.
///
/// **There is no row id.** The table is append only and is read as a filtered
/// scan, so a key would buy nothing; and the moment of the check orders the
/// rows by itself (two checks of one target are never in the same
/// microsecond).
///
/// **The moment is `checked_at`, not `at`** — `at` is a reserved word in
/// DuckDB and in PostgreSQL, and a column that has to be quoted in every
/// statement is a column that breaks one day.
///
/// **The columns come in four groups** — who was asked (`target_id` · `url` ·
/// `monitor_type`), when (`checked_at`), what came back (`ok` · the three
/// codes · `latency_ms` · `attempt_no` · `is_final`), and what went wrong
/// (`error` · `details` · `network_ok`).
///
/// ⇒ ⇒ **The three codes are three columns** (`http_code` · `transport_code`
/// · `biz_code`) ⇒ ⇒ — when the transport did not carry the request, the
/// other two are null ⇒ ⇒ — and they must not be folded into one field ⇒ ⇒
/// ⇒.
///
/// ⇒ ⇒ **Every column is open now** ⇒ ⇒ (the uptime has to be able to do
/// what Uptime Kuma does — twenty-nine kinds of probe, keyword and json
/// checks, a retry ladder ⇒ ⇒ — and a column that is added later is a
/// column the table has to be altered for ⇒ ⇒) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ `network_ok` is **null when the question did not arise** — a check
/// that succeeded says nothing about our network ⇒ ⇒ — and that is not the
/// same as `false` (we were offline) ⇒ ⇒.
pub const UPTIME_CHECK: &[Column] = &[
    // **Who was asked.**
    Column::required("target_id", Kind::Text),
    // **The org the check belongs to** — the tenant.
    //
    // **The engines that have no folders keep it in a column** ⇒ ⇒ (the
    // engine with folders has it in the file's name ⇒ ⇒) ⇒ ⇒ ⇒.
    Column::new("org_id", Kind::Text),
    Column::new("url", Kind::Text),
    Column::new("monitor_type", Kind::Text),
    // **When.**
    Column::required("checked_at", Kind::Time),
    // **What came back.**
    // **The status of the check** — the five values (see `crate::service::uptime`).
    //
    // **It may be null** ⇒ ⇒ — a shard from before the shape changed carries
    // the yes-or-no instead ⇒ ⇒, and the reader reads that as the status it
    // was ⇒ ⇒ ⇒.
    Column::new("status", Kind::Small),
    Column::new("http_code", Kind::Small),
    Column::new("transport_code", Kind::Small),
    Column::new("latency_ms", Kind::Int),
    // **Which attempt of the round.**
    Column::new("attempt_no", Kind::Small),
    Column::new("is_final", Kind::Bool),
    // **What went wrong.**
    Column::new("error", Kind::Text),
    Column::new("details", Kind::Text),
    Column::new("network_ok", Kind::Bool),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// The DuckDB spelling.
    struct Duck;

    impl Types for Duck {
        fn row_id(&self) -> String {
            "BIGINT NOT NULL".to_string()
        }
        fn text(&self) -> String {
            "VARCHAR".to_string()
        }
        fn blob(&self) -> String {
            "BLOB".to_string()
        }
        fn uuid(&self) -> String {
            "UUID".to_string()
        }
        fn event_id(&self) -> String {
            "UUID".to_string()
        }
        fn int(&self) -> String {
            "BIGINT".to_string()
        }
        fn small(&self) -> String {
            "INTEGER".to_string()
        }
        fn real(&self) -> String {
            "DOUBLE".to_string()
        }
        fn time(&self) -> String {
            "TIMESTAMP".to_string()
        }
        fn time_nano(&self) -> String {
            "TIMESTAMP_NS".to_string()
        }
        fn bool(&self) -> String {
            "BOOLEAN".to_string()
        }
        /// **A map** — DuckDB has one, and the value keeps its kind.
        fn map(&self, value: MapValue) -> String {
            match value {
                MapValue::Text => "MAP(VARCHAR,VARCHAR)".to_string(),
                MapValue::Real => "MAP(VARCHAR,DOUBLE)".to_string(),
                MapValue::Time => "MAP(VARCHAR,TIMESTAMP)".to_string(),
            }
        }
    }

    /// The SQLite spelling.
    struct Sqlite;

    impl Types for Sqlite {
        fn row_id(&self) -> String {
            "INTEGER PRIMARY KEY".to_string()
        }
        fn text(&self) -> String {
            "TEXT".to_string()
        }
        fn blob(&self) -> String {
            "BLOB".to_string()
        }
        fn uuid(&self) -> String {
            "TEXT".to_string()
        }
        fn event_id(&self) -> String {
            "BLOB".to_string()
        }
        fn int(&self) -> String {
            "INTEGER".to_string()
        }
        fn small(&self) -> String {
            "INTEGER".to_string()
        }
        fn real(&self) -> String {
            "REAL".to_string()
        }
        fn time(&self) -> String {
            "INTEGER".to_string()
        }
        fn time_nano(&self) -> String {
            "INTEGER".to_string()
        }
        fn bool(&self) -> String {
            "BOOLEAN".to_string()
        }
        /// **SQLite has no map** — a map is a JSON object in a text column.
        fn map(&self, _value: MapValue) -> String {
            "TEXT".to_string()
        }
    }

    /// The PostgreSQL spelling.
    struct Pg;

    impl Types for Pg {
        fn row_id(&self) -> String {
            "BIGSERIAL NOT NULL".to_string()
        }
        fn text(&self) -> String {
            "TEXT".to_string()
        }
        fn uuid(&self) -> String {
            "uuid".to_string()
        }
        fn blob(&self) -> String {
            "bytea".to_string()
        }
        fn event_id(&self) -> String {
            "uuid".to_string()
        }
        fn int(&self) -> String {
            "BIGINT".to_string()
        }
        fn small(&self) -> String {
            "INTEGER".to_string()
        }
        fn real(&self) -> String {
            "DOUBLE PRECISION".to_string()
        }
        fn time(&self) -> String {
            "BIGINT".to_string()
        }
        fn time_nano(&self) -> String {
            "BIGINT".to_string()
        }
        fn bool(&self) -> String {
            "BOOLEAN".to_string()
        }
        /// **PostgreSQL has no map** — a map is a JSON object in a JSONB column.
        fn map(&self, _value: MapValue) -> String {
            "JSONB".to_string()
        }
    }

    #[test]
    fn the_row_id_is_the_engines_own() {
        assert_eq!(column_ddl(&REVENUE[0], &Duck), "id BIGINT NOT NULL");
        assert_eq!(
            column_ddl(&REVENUE[0], &Sqlite),
            "id INTEGER PRIMARY KEY"
        );
        assert_eq!(column_ddl(&REVENUE[0], &Pg), "id BIGSERIAL NOT NULL");
    }

    #[test]
    fn the_event_id_is_the_same_value_in_every_engine() {
        // **Sixteen bytes everywhere** — the id is ours, not the engine's.
        assert_eq!(column_ddl(&EVENT[0], &Duck), "event_id UUID NOT NULL");
        assert_eq!(column_ddl(&EVENT[0], &Sqlite), "event_id BLOB NOT NULL");
        assert_eq!(column_ddl(&EVENT[0], &Pg), "event_id uuid NOT NULL");
        // The revenue table points at an event with the same id.
        assert_eq!(column_ddl(&REVENUE[3], &Duck), "event_id UUID");
        assert_eq!(column_ddl(&REVENUE[3], &Sqlite), "event_id BLOB");
        assert_eq!(column_ddl(&REVENUE[3], &Pg), "event_id uuid");
    }

    #[test]
    fn a_key_is_never_null() {
        assert_eq!(
            column_ddl(&WEBSITE[0], &Duck),
            "id VARCHAR PRIMARY KEY"
        );
        assert_eq!(
            column_ddl(&WEBSITE[0], &Sqlite),
            "id TEXT PRIMARY KEY"
        );
        assert_eq!(column_ddl(&WEBSITE[0], &Pg), "id TEXT PRIMARY KEY");
    }

    #[test]
    fn a_default_comes_after_not_null() {
        assert_eq!(
            column_ddl(&EVENT[5], &Duck),
            "ip VARCHAR NOT NULL DEFAULT ''"
        );
        assert_eq!(
            column_ddl(&EVENT[5], &Sqlite),
            "ip TEXT NOT NULL DEFAULT ''"
        );
        assert_eq!(column_ddl(&EVENT[5], &Pg), "ip TEXT NOT NULL DEFAULT ''");
    }

    #[test]
    fn the_three_engines_agree_on_the_columns() {
        // The same columns, in the same order — only the spelling differs.
        let duck = columns_ddl(EVENT, &Duck);
        let sqlite = columns_ddl(EVENT, &Sqlite);
        let pg = columns_ddl(EVENT, &Pg);

        let names_of = |ddl: &str| {
            ddl.split(", ")
                .map(|part| part.split(' ').next().unwrap().to_string())
                .collect::<Vec<String>>()
        };
        assert_eq!(names_of(&duck), names_of(&sqlite));
        assert_eq!(names_of(&duck), names_of(&pg));
        assert_eq!(names_of(&duck), names(EVENT));
    }
}
