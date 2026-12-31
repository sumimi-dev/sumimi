//! The queries — **one** set of statements, three dialects.
//!
//! The reports are the 口径: the numbers the site owner sees. They are written
//! down **once**, here, and each engine runs them in its own dialect.
//!
//! **Why this is not a copy.** A statement that exists in two places is a
//! statement that answers two questions: the day the 口径 changes, one of them
//! is changed and the other is not, and the two engines disagree about the
//! numbers — with nothing to say so. That is not a theory: the PostgreSQL
//! backend (in the private repository) kept the visitor count of v9 and the
//! session-length anchor of v8 long after the other two engines had moved to
//! v10, and its report of the page views over time was reading microseconds
//! as if they were seconds.
//!
//! ⇒ ⇒ So the statement is here, and what an engine has to say is **how it
//! spells things**: the placeholder, the moment, the larger of two values, the
//! bucket. Everything else — the columns, the conditions, the counts — is
//! written once, and a change to the 口径 is a change to one file.

use chrono::NaiveDateTime;
use uuid::Uuid;

use crate::service::otel::OtelQuery;
use crate::service::storage::{Dimension, ReportQuery, TimeRange, PAGEVIEWS};

/// A parameter of a statement, in the shape every engine understands.
///
/// The engine turns it into its own value: DuckDB wants a timestamp, SQLite
/// and PostgreSQL want microseconds since the epoch.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    /// Text.
    Text(String),
    /// A whole number.
    Int(i64),
    /// **A small whole number** — the kind of column it goes into is a
    /// `SmallInt` in one engine and an `Int32` in another ⇒ ⇒ — so the
    /// severity is bound as the small number it is ⇒ ⇒ ⇒.
    Small(i32),
    /// A number with a fraction.
    Float(f64),
    /// A sixteen-byte id.
    Uuid(Uuid),
    /// **The event id** — the id of an event, in the shape the engine keeps it.
    ///
    /// It is a variant of its own because the two engines keep it in
    /// different shapes: DuckDB has a uuid type and takes the id as it is,
    /// SQLite has not and takes the **sixteen bytes** the id is made of.
    /// ⇒ ⇒ The statement says `event_id` and each engine says how it binds
    /// it; the comparison itself is the same on both sides.
    EventId(Uuid),
    /// A moment in time.
    Time(NaiveDateTime),
    /// Nothing at all.
    Null,
}

/// How an engine spells the things that differ.
///
/// The list is short **on purpose**: it is the whole of what the engines do
/// not agree on. Everything else — the columns, the conditions, the counts —
/// is in the statements below, and is the same for everybody.
pub trait Dialect {
    /// The n-th placeholder: `?`, `?1`, `$1`.
    fn placeholder(&self, n: usize) -> String;

    /// **The condition for "the text has this in it"** — the statement and the
    /// value that goes with it.
    ///
    /// ⇒ ⇒ **The default is the SQL standard's `LIKE '%term%'`** ⇒ ⇒ ⇒ — with
    /// the wildcards of the term escaped ⇒ ⇒ ⇒ ⇒ — **and ClickHouse takes the
    /// other road** ⇒ ⇒ ⇒ ⇒ (`position`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — because the `ESCAPE`
    /// clause is young there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn contains(&self, column: &str, placeholder: &str, term: &str) -> (String, Param) {
        let escaped = term
            .to_lowercase()
            .replace('!', "!!")
            .replace('%', "!%")
            .replace('_', "!_");
        (
            format!("LOWER({column}) LIKE {placeholder} ESCAPE '!'"),
            Param::Text(format!("%{escaped}%")),
        )
    }

    /// **How many different values there are** — the spelling of it.
    ///
    /// ⇒ ⇒ **ClickHouse reads `countDistinct(x)`, not `COUNT(DISTINCT x)`** ⇒ ⇒
    /// ⇒ ⇒ — the second spelling arrived in ClickHouse 26.x ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    /// ⇒ — and the older servers say "aggregate function COUNT requires
    /// zero or one argument" ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    fn count_distinct(&self, expr: &str) -> String {
        format!("COUNT(DISTINCT {expr})")
    }

    /// A moment, in microseconds since the epoch.
    ///
    /// DuckDB keeps the moments as timestamps, so it has to count the
    /// microseconds; the other two keep the microseconds already.
    fn epoch_us(&self, expr: &str) -> String;

    /// The larger of two values.
    fn greatest(&self, a: &str, b: &str) -> String;

    /// A number with a fraction.
    fn cast_double(&self, expr: &str) -> String;

    /// The bucket a moment falls into.
    fn bucket(&self, granularity: Granularity, expr: &str) -> String;

    /// The **fact table**, as this engine names it.
    ///
    /// **The name is the engine's business; the columns are not.** The
    /// engines that keep one file per site put the site's file in front of
    /// the table (`s_1a2b….website_event`), the ones that keep everything in
    /// one database do not (`event`).
    ///
    /// ⇒ ⇒ The statement above says `FROM {table}` and the dialect fills it
    /// in ⇒ ⇒ ⇒ the **口径** does not know where the rows live ⇒ ⇒ ⇒ the
    /// shape of the storage is free to change without touching a single
    /// number.
    fn event_table(&self, website_id: &str) -> String;

    /// The **revenue table**, as this engine names it.
    fn revenue_table(&self, website_id: &str) -> String;

    /// **The event id, as text.**
    ///
    /// The id is sixteen bytes. DuckDB has a uuid type and prints it in the
    /// standard form; SQLite has not, so the bytes are put into that form by
    /// hand.
    ///
    /// ⇒ ⇒ **the same string in both engines** — the API is one API, and the
    /// id that comes out of it is the same id in either.
    fn event_id_text(&self, expr: &str) -> String;

    // ----------------------------------------------------------------------------------
    // The telemetry
    //
    // ⇒ ⇒ The telemetry's tables are the same everywhere (see [`crate::service::schema`]), but
    // ⇒ ⇒ ⇒ **where they live and how a moment is counted are the engine's business**
    // ⇒ ⇒ ⇒ — the same way the web's tables are.
    // ----------------------------------------------------------------------------------

    /// **The telemetry table, as this engine names it.**
    ///
    /// **The engines that keep one file per org put the org's file in front
    /// of the table** (`o_….otel_log`) ⇒ ⇒ — the ones that keep everything in
    /// one database do not (`otel_log`), and the org is a column there ⇒ ⇒
    /// ⇒.
    ///
    /// ⇒ ⇒ **The source and the qualifier are apart** ⇒ ⇒ — the cold tier
    /// reads the hot rows and the shards as one table, and that table has no
    /// name of its own ⇒ ⇒ ⇒ (see [`OtelTable`]) ⇒ ⇒ ⇒.
    fn otel_table(&self, org_id: &str, table: &str) -> OtelTable;

    /// **A moment in nanoseconds, as the column's own type.**
    ///
    /// ⇒ ⇒ **The condition is on the column** ⇒ ⇒ — the nanoseconds are
    /// turned into the engine's moment on the other side of the comparison
    /// ⇒ ⇒ ⇒ — so the engine still prunes with its own key (or its own
    /// index) ⇒ ⇒ ⇒.
    fn ns_moment(&self, expr: &str) -> String;

    /// **A moment in nanoseconds, as a whole number.**
    ///
    /// **The telemetry's moments are nanoseconds** ⇒ ⇒ — OTel's own unit ⇒ ⇒
    /// ⇒ — and DuckDB keeps them as `TIMESTAMP_NS` ⇒ ⇒ (so they have to be
    /// counted) ⇒ ⇒ ⇒; the other three keep the nanoseconds already ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The column is named with its table** ⇒ ⇒ — ClickHouse reads an
    /// alias in the same list as the column it is made of ⇒ ⇒ ⇒ — so the
    /// name has to be the whole one ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The name is the qualifier** ⇒ ⇒ — the table's own name, or the
    /// alias the cold tier's union is given ⇒ ⇒ ⇒.
    fn epoch_ns(&self, qualifier: &str, column: &str) -> String;

    /// **The bucket a moment in nanoseconds falls into.**
    ///
    /// **The bucket is an absolute multiple of the width** ⇒ ⇒ — the epoch is
    /// the zero of the count ⇒ ⇒ ⇒ — so the buckets of two resources line up,
    /// and so do the buckets of two requests ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The division is an integer one** ⇒ ⇒ — a float division would
    /// lose the nanoseconds (a double holds fifteen digits, and a moment has
    /// nineteen) ⇒ ⇒ ⇒.
    fn ns_bucket(&self, expr: &str, width: i64) -> String;

    /// **The value of one attribute**, out of a map column.
    ///
    /// **This is the least portable thing in the whole layer** ⇒ ⇒ — the map
    /// is a map in DuckDB and in ClickHouse, and a JSON document in SQLite
    /// and in PostgreSQL ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ The key is put in as a literal ⇒ ⇒ (no engine can bind the key of
    /// a map) ⇒ ⇒ — so it is checked before it gets here ⇒ ⇒ ⇒ (see
    /// [`crate::service::otel::is_attribute_key`]) ⇒ ⇒ ⇒.
    fn attr_value(&self, column: &str, key: &str) -> String;

    /// **The text of one attribute** — NULL when the attribute is not there.
    ///
    /// **A missing attribute is not an empty text** ⇒ ⇒ — a row that has no
    /// `http.route` is not a row whose route is the empty text ⇒ ⇒ ⇒ — so
    /// the value is NULL ⇒ ⇒ ⇒ — and `!=` does not match it ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The engines do not agree on what a missing key is** ⇒ ⇒ —
    /// DuckDB says NULL and ClickHouse says the empty string ⇒ ⇒ ⇒ — so
    /// each engine is asked in its own way ⇒ ⇒ ⇒.
    fn attr_text(&self, column: &str, key: &str) -> String;

    /// **The number of one attribute** — NULL when the attribute is not there
    /// or is not a number.
    ///
    /// ⇒ ⇒ **The number map is a map of numbers** ⇒ ⇒ — but the engines that
    /// keep a map as a document have to be asked whether the value is a
    /// number before it is compared as one ⇒ ⇒ ⇒ — and a text that is not a
    /// number is not zero ⇒ ⇒ ⇒.
    fn attr_number(&self, column: &str, key: &str) -> String;

    /// **The condition that says the attribute has the text in it.**
    ///
    /// **It is a search, not a pattern** ⇒ ⇒ — the reader types a part of a
    /// value and wants the rows that have it ⇒ ⇒ ⇒.
    fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String;

    /// **The value as text** ⇒ ⇒ — the facet groups by the value of an
    /// attribute ⇒ ⇒ ⇒ — and a number has to be spelled to be a group ⇒ ⇒
    /// ⇒.
    fn as_text(&self, expr: &str) -> String;

    /// **The condition that says the column has the text in it.**
    ///
    /// **It is a search, not a pattern** ⇒ ⇒ — the reader types a part of a
    /// body and wants the rows that have it ⇒ ⇒ ⇒ — so the text is compared
    /// as it is ⇒ ⇒ (no wildcards, nothing to escape) ⇒ ⇒ ⇒.
    fn contains_text(&self, column: &str, placeholder: &str) -> String;
}

/// How fine the buckets of a time series are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Granularity {
    /// One hour.
    Hour,
    /// One day.
    Day,
    /// One week — **the week starts on Monday**.
    Week,
    /// One month.
    Month,
}

impl Granularity {
    /// The name the engines spell it with.
    pub fn name(self) -> &'static str {
        match self {
            Granularity::Hour => "hour",
            Granularity::Day => "day",
            Granularity::Week => "week",
            Granularity::Month => "month",
        }
    }
}

/// A day, in seconds — the unit the ladder below is counted in.
const DAY: i64 = 24 * 3600;

/// The bucket size of a window: **the longer the window, the fewer the buckets.**
///
/// | the window | the bucket | about how many |
/// | --- | --- | ---: |
/// | two days or less | an hour | 48 |
/// | ninety days or less | a day | 90 |
/// | two years or less | a week | 104 |
/// | longer | a month | 36 |
///
/// ⇒ ⇒ **The number that crosses the wire is the size of the window, not the
/// size of the table** ⇒ ⇒ ⇒ — three years read by the day is a thousand and
/// sixty-six buckets (79 KB); read by the month it is thirty-six (2.6 KB) ⇒ ⇒
/// ⇒ and the chart says the same thing either way ⇒ ⇒ ⇒.
pub fn granularity_for(range: &TimeRange) -> Granularity {
    let seconds = (range.end - range.start).num_seconds();
    if seconds <= 2 * DAY {
        Granularity::Hour
    } else if seconds <= 90 * DAY {
        Granularity::Day
    } else if seconds <= 730 * DAY {
        Granularity::Week
    } else {
        Granularity::Month
    }
}

/// The conditions of a report — and the values that go with them.
///
/// The clause and the values are built together, so a backend cannot ask for
/// one and forget the other.
pub struct Filters {
    clauses: Vec<String>,
    values: Vec<Param>,
}

impl Filters {
    /// The filters of a **report**: the marked traffic is left out.
    ///
    /// The bots, the developer's own traffic, and whatever else the site owner
    /// tagged are not part of the numbers — the dashboard can ask for them.
    pub fn new(query: &ReportQuery, dialect: &dyn Dialect) -> Self {
        let mut filters = Filters::logs(query, dialect);
        // The marked traffic — the bots, the developer's own traffic — is not
        // part of the numbers, unless the dashboard asks for its kinds.
        let (clause, values) =
            not_marked(&query.include_markers, dialect, filters.values.len());
        filters.clauses.push(clause);
        filters.values.extend(values);
        filters
    }

    /// The filters of a **log**: everything is there.
    ///
    /// The session list and the event list are logs — they show what happened,
    /// tagged or not. The reports about the tags are logs too: they are the
    /// report *about* the tagged traffic.
    pub fn logs(query: &ReportQuery, dialect: &dyn Dialect) -> Self {
        let mut filters = Filters {
            clauses: vec![format!("website_id = {}", dialect.placeholder(1))],
            values: vec![Param::Text(query.website_id.clone())],
        };
        filters.push_time("created_at >= ", query.range.start, dialect);
        filters.push_time("created_at < ", query.range.end, dialect);

        for (column, value) in query.dimensions.filters() {
            if let Some(value) = value.as_ref().filter(|v| !v.is_empty()) {
                filters.push_text(column, value, dialect);
            }
        }

        filters
    }

    /// **The filters of the revenue** — the site and the window, and nothing
    /// else.
    ///
    /// **The revenue table has no dimensions** ⇒ ⇒ — it is a table of its own
    /// (the owner writes it, not the tracker) ⇒ ⇒ ⇒ so a filter on a page or
    /// on a browser has **no column to sit on** ⇒ ⇒ ⇒ ⇒ — and the statement
    /// would not run at all ⇒ ⇒ ⇒ ⇒.
    pub fn revenue(query: &ReportQuery, dialect: &dyn Dialect) -> Self {
        let mut filters = Filters {
            clauses: vec![format!("website_id = {}", dialect.placeholder(1))],
            values: vec![Param::Text(query.website_id.clone())],
        };
        filters.push_time("created_at >= ", query.range.start, dialect);
        filters.push_time("created_at < ", query.range.end, dialect);
        filters
    }

    /// Add a condition on a moment.
    fn push_time(&mut self, column: &str, value: NaiveDateTime, dialect: &dyn Dialect) {
        self.clauses.push(format!(
            "{column}{}",
            dialect.placeholder(self.values.len() + 1)
        ));
        self.values.push(Param::Time(value));
    }

    /// Add a condition on a text that **contains** another.
    ///
    /// **The search** ⇒ ⇒ (the reader types a part of a name and wants the
    /// rows that have it ⇒ ⇒) ⇒ ⇒ — on both sides in lower case ⇒ ⇒ (so the
    /// search does not care about the case ⇒ ⇒) ⇒ ⇒, and with the wildcards
    /// of `LIKE` escaped ⇒ ⇒ (a reader who types `%` means a percent sign
    /// ⇒ ⇒) ⇒ ⇒.
    ///
    /// **The escape character is `!` and not `\`** ⇒ ⇒ ⇒ — because ClickHouse
    /// reads a backslash as an escape inside a string literal ⇒ ⇒ ⇒ so
    /// `ESCAPE '\'` is a string that never ends there ⇒ ⇒ ⇒ ⇒ and the search
    /// on that engine does not run at all ⇒ ⇒ ⇒ ⇒. **A `!` means nothing in
    /// any of the four** ⇒ ⇒ ⇒ ⇒.
    fn push_contains(&mut self, column: &str, value: &str, dialect: &dyn Dialect) {
        let placeholder = dialect.placeholder(self.values.len() + 1);
        let (clause, bound) = dialect.contains(column, &placeholder, value);
        self.clauses.push(clause);
        self.values.push(bound);
    }

    /// Add a condition on a text.
    fn push_text(&mut self, column: &str, value: &str, dialect: &dyn Dialect) {
        self.clauses.push(format!(
            "{column} = {}",
            dialect.placeholder(self.values.len() + 1)
        ));
        self.values.push(Param::Text(value.to_string()));
    }

    /// The SQL condition.
    pub fn clause(&self) -> String {
        self.clauses.join(" AND ")
    }

    /// The parameters, in order.
    pub fn values(&self) -> &[Param] {
        &self.values
    }
}

/// The condition that leaves the **marked** traffic out of the numbers, and
/// the values that go with it.
///
/// `included` is the kinds the dashboard asked for — a group stands for the
/// kinds in it, so picking a group picks all of them. `start` is how many
/// values are already in the statement: the placeholders are numbered from
/// there, so the whole statement is numbered once.
fn not_marked(included: &[String], dialect: &dyn Dialect, start: usize) -> (String, Vec<Param>) {
    let all = crate::service::storage::marker_tags();
    let included = crate::service::storage::expand_markers(included);

    let mut clause = String::from("tag IS NULL");
    let mut values: Vec<Param> = Vec::new();

    if !all.is_empty() {
        clause.push_str(" OR (");
        for (index, _) in all.iter().enumerate() {
            if index > 0 {
                clause.push_str(" AND ");
            }
            clause.push_str(&format!(
                "tag <> {}",
                dialect.placeholder(start + values.len() + 1)
            ));
            values.push(Param::Text((*all[index]).to_string()));
        }
        clause.push(')');
    }

    if !included.is_empty() {
        clause.push_str(" OR tag IN (");
        for (index, _) in included.iter().enumerate() {
            if index > 0 {
                clause.push_str(", ");
            }
            clause.push_str(&dialect.placeholder(start + values.len() + 1));
            values.push(Param::Text(included[index].clone()));
        }
        clause.push(')');
    }

    // **The parentheses are not decoration.** The clause is joined to the
    // others with `AND`, and `AND` binds tighter than `OR` — so an unbracketed
    // `tag IS NULL OR (...)` turns the whole condition into
    // `(... AND tag IS NULL) OR (...)`: the second half has no website and no
    // time in it, and every unmarked row of the database gets counted.
    //
    // ⇒ ⇒ The clause is bracketed, so it is one condition among the others.
    (format!("({clause})"), values)
}

/// A statement and the values that go with it.
pub struct Statement {
    /// The SQL.
    pub sql: String,
    /// The values, in the order the placeholders ask for them.
    pub values: Vec<Param>,
}

impl Statement {
    /// A statement with no values of its own.
    fn of(sql: String, values: Vec<Param>) -> Self {
        Self { sql, values }
    }
}

/// The summary of a window: the page views, the visitors and the visits.
///
/// **The rule is Umami's** (since v12): the visitors and the visits are
/// counted over the groups that have **at least one page view** — so a
/// visitor whose only event was a custom event is not a visitor, and the
/// visit it was in is not a visit.
///
/// ⇒ ⇒ That is what the reference implementation's statement does (its
/// `having c > 0`), and it is the same rule spelled differently: **a group
/// with a page view is a group with a page-view row** ⇒ ⇒ ⇒ so counting the
/// distinct ids over the page-view rows counts exactly the same ids ⇒ ⇒ ⇒
/// and the two datasets agree on every number.
///
/// **The two ids are the ones Umami counts.** The visitors are the distinct
/// `session_id` (our visitor — Umami's name for the same thing) and the
/// visits are the distinct `visit_id` (our session). The names are the
/// reference implementation's, so the two statements are the same statement.
pub fn summary(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);
    let sql = format!(
        "SELECT COUNT(CASE WHEN {pageviews} THEN 1 END) AS pageviews,
                {visitors} AS visitors,
                {visits} AS visits
         FROM {table} WHERE {filters}",
        pageviews = PAGEVIEWS,
        visitors = dialect.count_distinct(&format!("CASE WHEN {PAGEVIEWS} THEN session_id END")),
        visits = dialect.count_distinct(&format!("CASE WHEN {PAGEVIEWS} THEN visit_id END")),
        table = dialect.event_table(&query.website_id),
        filters = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The bounces and the average session length of a window.
///
/// A bounce is a session with a single **page view** that did not fire a
/// custom event — the same rule the reference implementation uses.
///
/// The **anchor** of the length is the moment the session started, and it is
/// the `session_start` the row carries — so it is the *algorithmic* start,
/// not the first event the report happened to see. A session the client named
/// has no start (there is no moment to remember), so those fall back to the
/// span between the first and the last page view of the group.
pub fn summary_sessions(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);
    // The span of the session: from its start to its last page view.
    //
    // **The `CASE` and not the `FILTER`** ⇒ ⇒ ⇒ — because ClickHouse gives
    // the **default value** (the epoch) when a filter leaves no rows, and
    // the other three give NULL ⇒ ⇒ ⇒ ⇒ — so a visit that has only a custom
    // event would count as a visit that began in 1970 ⇒ ⇒ ⇒ ⇒. **The `CASE`
    // makes the empty case a NULL on every engine** ⇒ ⇒ ⇒ ⇒.
    let last = dialect.epoch_us(&format!(
        "MAX(CASE WHEN {PAGEVIEWS} THEN created_at END)"
    ));
    let first = dialect.epoch_us(&format!(
        "MIN(CASE WHEN {PAGEVIEWS} THEN created_at END)"
    ));
    let start = dialect.epoch_us("MIN(session_start)");
    let span = format!(
        "{last} - CASE WHEN MIN(session_start) IS NULL THEN {first} ELSE {start} END"
    );
    let sql = format!(
        "SELECT COUNT(CASE WHEN n = 1 AND custom = 0 THEN 1 END) AS bounces,
                {average} AS average_duration
         FROM (
             SELECT visit_id,
                    COUNT(CASE WHEN {pageviews} THEN 1 END) AS n,
                    MAX(CASE WHEN event_type = 'event' THEN 1 ELSE 0 END) AS custom,
                    CASE
                        WHEN MAX(CASE WHEN {pageviews} THEN created_at END) IS NULL THEN NULL
                        ELSE {greatest} / 1000000.0
                    END AS d
             FROM {table} WHERE {filters}
             GROUP BY visit_id
         ) AS sessions",
        average = dialect.cast_double("COALESCE(AVG(d), 0)"),
        greatest = dialect.greatest(&span, "0"),
        pageviews = PAGEVIEWS,
        table = dialect.event_table(&query.website_id),
        filters = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The breakdown of one dimension.
///
/// Content dimensions count views, audience dimensions count visitors.
pub fn breakdown(
    query: &ReportQuery,
    dimension: Dimension,
    dialect: &dyn Dialect,
) -> Statement {
    // The breakdown of the **tags** is the report *about* the tagged traffic:
    // it has to see it.
    let mut filters = if dimension == Dimension::Tag {
        Filters::logs(query, dialect)
    } else {
        Filters::new(query, dialect)
    };

    // **The search** ⇒ ⇒ (the reader types a part of a name ⇒ ⇒ — the rows
    // that have it are the answer ⇒ ⇒) ⇒ ⇒ — and it is on the column the
    // report groups by ⇒ ⇒ (so the answer is the breakdown of the rows that
    // match ⇒ ⇒) ⇒ ⇒.
    if let Some(term) = query.search.as_ref().filter(|t| !t.is_empty()) {
        filters.push_contains(dimension.column(), term, dialect);
    }

    // The visitors are counted by their **id** — the hash of the address and
    // the agent. It is stored, so the count does not depend on the raw
    // address being stored too (it is not, by default). The column is
    // `session_id` (Umami's name for the visitor).
    let aggregate = match dimension.aggregate() {
        "views" => "COUNT(*)".to_string(),
        _ => dialect.count_distinct("session_id"),
    };

    let sql = format!(
        "SELECT COALESCE({column}, 'unknown') AS name, {aggregate} AS value
         FROM {table} WHERE {where_clause} AND {pageviews}
         GROUP BY name
         ORDER BY value DESC, name ASC
         LIMIT {limit}",
        column = dimension.column(),
        aggregate = aggregate,
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        pageviews = PAGEVIEWS,
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The aggregate of every country over a window.**
///
/// **The same three counts the summary gives, grouped by the country** ⇒ ⇒ ⇒
/// — the map's hover wants the country's own numbers, not one of them ⇒ ⇒ ⇒.
///
/// **The rule is the summary's rule** ⇒ ⇒ (the visitors and the visits are
/// counted over the groups that have at least one page view) ⇒ ⇒ ⇒ — so the
/// countries add up to the site.
pub fn country_metrics(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);
    let sql = format!(
        "SELECT COALESCE({column}, 'unknown') AS name,
                COUNT(CASE WHEN {pageviews} THEN 1 END) AS pageviews,
                {visitors} AS visitors,
                {visits} AS visits
         FROM {table} WHERE {filters}
         GROUP BY name
         ORDER BY visitors DESC, name ASC",
        column = Dimension::Region.column(),
        pageviews = PAGEVIEWS,
        visitors = dialect.count_distinct(&format!("CASE WHEN {PAGEVIEWS} THEN session_id END")),
        visits = dialect.count_distinct(&format!("CASE WHEN {PAGEVIEWS} THEN visit_id END")),
        table = dialect.event_table(&query.website_id),
        filters = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The page views over time.
pub fn timeseries(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);

    // **The buckets follow the window** ⇒ ⇒ ⇒ (three years read by the day is
    // a thousand and sixty-six of them; read by the month it is thirty-six ⇒ ⇒
    // ⇒ — and the number on the wire is what the reader feels ⇒ ⇒ ⇒).
    let granularity = granularity_for(&query.range);

    // **The metric is the aggregate** ⇒ ⇒ ⇒ (the page views are the rows
    // ⇒ ⇒ ⇒; the visitors are the people ⇒ ⇒ ⇒; the views are the trips
    // ⇒ ⇒ ⇒) ⇒ ⇒ ⇒ — and the shape of the answer does not change ⇒ ⇒ ⇒.
    let aggregate = match query.metric.as_deref() {
        Some("visitors") => dialect.count_distinct("session_id"),
        Some("views") => dialect.count_distinct("visit_id"),
        _ => "COUNT(*)".to_string(),
    };

    let sql = format!(
        "SELECT {bucket} AS bucket, {aggregate} AS value
         FROM {table} WHERE {where_clause} AND {pageviews}
         GROUP BY bucket
         ORDER BY bucket ASC",
        aggregate = aggregate,
        bucket = dialect.bucket(granularity, "created_at"),
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        pageviews = PAGEVIEWS,
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The custom events, grouped by name.
pub fn events(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);
    let sql = format!(
        "SELECT COALESCE(event_name, 'unknown') AS name, COUNT(*) AS value
         FROM {table}
         WHERE {where_clause} AND event_type = 'event'
         GROUP BY name
         ORDER BY value DESC, name ASC
         LIMIT {limit}",
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The query strings of the page views.
pub fn query_strings(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::new(query, dialect);
    let sql = format!(
        "SELECT url_query, COUNT(*) AS value FROM {table}
         WHERE {where_clause} AND {pageviews} AND url_query IS NOT NULL AND url_query <> ''
         GROUP BY url_query ORDER BY value DESC LIMIT 1000",
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        pageviews = PAGEVIEWS,
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The raw event log.
///
/// **The properties are in the row** — the three map columns beside it ⇒ ⇒
/// the log is one statement, and a row carries its own properties.
pub fn event_log(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::logs(query, dialect);
    let sql = format!(
        "SELECT {event_id} AS event_id, website_id, visit_id, session_id, created_at, event_name, url_path, hostname, channel,
                referrer_domain, referrer_path, referrer_query, region, city, browser, os,
                utm_source, utm_medium, utm_campaign, lcp, inp, cls, device,
                props_string, props_number, props_date
         FROM {table} WHERE {where_clause}
         ORDER BY created_at DESC, event_id DESC
         LIMIT {limit} OFFSET {offset}",
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        event_id = dialect.event_id_text("event_id"),
        limit = query.limit.clamp(1, 1000),
        offset = query.offset.max(0),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The most recent events of a window, newest first.
///
/// This is what the session log is built from: the log reads the last few
/// thousand rows, not the whole window, so its cost does not grow with the
/// size of the database.
pub fn recent_events(query: &ReportQuery, limit: i64, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::logs(query, dialect);
    let sql = format!(
        "SELECT {event_id} AS event_id, visit_id, session_start, created_at, url_path, page_title, referrer_domain, referrer_path,
                hostname, channel, browser, os, device, region, subdivision, city, language, screen,
                ip_prefix, user_agent
         FROM {table} WHERE {where_clause}
         ORDER BY created_at DESC, event_id DESC
         LIMIT {limit}",
        table = dialect.event_table(&query.website_id),
        where_clause = filters.clause(),
        event_id = dialect.event_id_text("event_id"),
        limit = limit.clamp(1, 1_000_000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The revenue of a window.
///
/// The revenue is written by the site owner, not by the tracker — so it has no
/// marker, and the `revenue` table has no `tag` column to leave the marked
/// traffic out by. ⇒ ⇒ **And it has no dimensions either** ⇒ ⇒ — the table
/// is a table of its own ⇒ ⇒ ⇒ so the filters are **the site and the window**
/// ⇒ ⇒ ⇒ and nothing else ⇒ ⇒ ⇒.
pub fn revenue(query: &ReportQuery, dialect: &dyn Dialect) -> Statement {
    let filters = Filters::revenue(query, dialect);
    let sql = format!(
        "SELECT id, website_id, visit_id, {event_id} AS event_id, event_name, currency, revenue, created_at
         FROM {table} WHERE {where_clause}
         ORDER BY created_at DESC, id DESC
         LIMIT {limit} OFFSET {offset}",
        table = dialect.revenue_table(&query.website_id),
        event_id = dialect.event_id_text("event_id"),
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
        offset = query.offset.max(0),
    );
    Statement::of(sql, filters.values().to_vec())
}


// --------------------------------------------------------------------------------------
// The telemetry
// --------------------------------------------------------------------------------------

/// **The telemetry's table, as a statement names it** — the source and the
/// qualifier.
///
/// **The source is what the statement reads from** ⇒ ⇒ — the table itself,
/// or the union of the hot rows and the cold ones ⇒ ⇒ ⇒.
///
/// **The qualifier is how a column of it is named** ⇒ ⇒ — the table's own
/// name, or the alias the union is given ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The two are apart because the union has no name** ⇒ ⇒ — the cold
/// tier reads the hot rows and the shards as **one table** ⇒ ⇒ — and a
/// statement has to be able to say "the moment of that table" either way ⇒ ⇒
/// ⇒.
#[derive(Debug, Clone)]
pub struct OtelTable {
    /// The source — what the statement reads from (`FROM {source}`).
    pub source: String,
    /// The qualifier — how a column of the source is named
    /// (`{qualifier}.{column}`).
    pub qualifier: String,
}

impl OtelTable {
    /// **A table of its own** — the source and the qualifier are the same.
    pub fn named(name: &str) -> Self {
        OtelTable {
            source: name.to_string(),
            qualifier: name.to_string(),
        }
    }
}

/// **The conditions of a telemetry read** — and the values that go with them.
///
/// The clause and the values are built together, so a backend cannot ask for
/// one and forget the other (the same rule as the web's filters).
pub struct OtelFilters {
    clauses: Vec<String>,
    values: Vec<Param>,
}

impl OtelFilters {
    /// **The org alone** — the one condition every statement about the
    /// telemetry has.
    pub fn org(query: &OtelQuery, dialect: &dyn Dialect) -> Self {
        let mut filters = OtelFilters {
            clauses: Vec::new(),
            values: Vec::new(),
        };
        filters.push_text("org_id", &query.org_id, dialect);
        filters
    }

    /// **The window** — the org, the two moments, and the resource when the
    /// caller named one.
    ///
    /// **The org is a condition in every engine** ⇒ ⇒ — the engines that keep
    /// one file per org have the column too, and the ones that keep one
    /// database need it ⇒ ⇒ ⇒.
    pub fn window(query: &OtelQuery, qualifier: &str, dialect: &dyn Dialect) -> Self {
        Self::window_at(query, qualifier, "timestamp", dialect)
    }

    /// **The window, on the column that holds the moment** ⇒ ⇒ — the log
    /// table's moment is `timestamp` ⇒ ⇒ and the span table's is
    /// `start_timestamp` ⇒ ⇒ ⇒ ⇒.
    pub fn window_at(
        query: &OtelQuery,
        qualifier: &str,
        column: &str,
        dialect: &dyn Dialect,
    ) -> Self {
        let mut filters = OtelFilters {
            clauses: Vec::new(),
            values: Vec::new(),
        };
        // **The column is named with its table** ⇒ ⇒ — the log page's own
        // list has an alias called `timestamp` ⇒ ⇒ (the moment in
        // nanoseconds) ⇒ ⇒ ⇒ — and ClickHouse reads that alias in the
        // conditions ⇒ ⇒ ⇒ — so the condition names the whole column ⇒ ⇒
        // ⇒.
        //
        // ⇒ ⇒ **The org is named with its table too** ⇒ ⇒ — the facet joins
        // the resource's table ⇒ ⇒ ⇒ — and two tables have an org and a
        // resource ⇒ ⇒ ⇒ — so the condition has to say which one it means
        // ⇒ ⇒ ⇒.
        filters.push_text(&format!("{qualifier}.org_id"), &query.org_id, dialect);
        let at = format!("{qualifier}.{column}");
        filters.push_time(&at, ">=", query.start_nanos, dialect);
        filters.push_time(&at, "<", query.end_nanos, dialect);
        // **The resources are a list** ⇒ ⇒ — a service is a set of pods ⇒ ⇒
        // ⇒ — and the pods are the resources ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒**
        // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        if !query.resource_ids.is_empty() {
            let placeholders: Vec<String> = (0..query.resource_ids.len())
                .map(|index| dialect.placeholder(filters.values.len() + index + 1))
                .collect();
            filters.clauses.push(format!(
                "{qualifier}.resource_id IN ({})",
                placeholders.join(", ")
            ));
            for resource in &query.resource_ids {
                filters.values.push(Param::Text(resource.clone()));
            }
        }
        filters
    }

    /// **The page of spans** — the window's conditions, and the trace.
    ///
    /// ⇒ ⇒ **The moment of a span is when it began** ⇒ ⇒ — `start_timestamp`
    /// ⇒ ⇒ ⇒ — so the window holds the spans that began in it ⇒ ⇒ ⇒.
    pub fn spans(query: &OtelQuery, qualifier: &str, dialect: &dyn Dialect) -> Self {
        let mut filters = Self::window_at(query, qualifier, "start_timestamp", dialect);
        // **One trace** ⇒ ⇒ — the chain of one request ⇒ ⇒ ⇒.
        if let Some(trace) = query.trace_id.as_ref().filter(|t| !t.is_empty()) {
            filters.push_text("trace_id", trace, dialect);
        }
        // **The reader's own conditions** ⇒ ⇒ — the filter's words ⇒ ⇒ ⇒.
        filters.conditions(&query.conditions, qualifier, crate::service::otel_filter::Signal::Traces, dialect);
        filters
    }

    /// **The page of logs** — the window's conditions, and the severity, the
    /// text and the cursor.
    pub fn logs(query: &OtelQuery, qualifier: &str, dialect: &dyn Dialect) -> Self {
        let mut filters = OtelFilters::window(query, qualifier, dialect);
        // **The severities are a list** ⇒ ⇒ — the reader picks the bands
        // they want ⇒ ⇒ ⇒ — and a range would bring the bands in between
        // along with it ⇒ ⇒ ⇒ ⇒.
        if !query.severities.is_empty() {
            // **The n-th placeholder takes the n-th value** ⇒ ⇒ — so the
            // placeholders are counted before the values are pushed ⇒ ⇒ ⇒.
            let placeholders: Vec<String> = (0..query.severities.len())
                .map(|index| dialect.placeholder(filters.values.len() + index + 1))
                .collect();
            filters
                .clauses
                .push(format!("severity_number IN ({})", placeholders.join(", ")));
            for severity in &query.severities {
                filters.values.push(Param::Small(*severity));
            }
        }
        // **One trace** ⇒ ⇒ — the records of one request's chain ⇒ ⇒ ⇒.
        if let Some(trace) = query.trace_id.as_ref().filter(|t| !t.is_empty()) {
            filters.push_text("trace_id", trace, dialect);
        }
        if let Some(text) = query.text.as_ref().filter(|t| !t.is_empty()) {
            let placeholder = dialect.placeholder(filters.values.len() + 1);
            filters.clauses.push(dialect.contains_text("body", &placeholder));
            // **The text goes in as it is, in lower case** ⇒ ⇒ — the search
            // does not care about the case ⇒ ⇒ ⇒.
            filters.values.push(Param::Text(text.to_lowercase()));
        }
        if let Some(before) = query.before_nanos {
            let at = format!("{qualifier}.timestamp");
            filters.push_time(&at, "<", before, dialect);
        }
        // **The reader's own conditions** ⇒ ⇒ — the filter's words ⇒ ⇒ ⇒.
        filters.conditions(&query.conditions, qualifier, crate::service::otel_filter::Signal::Logs, dialect);
        filters
    }

    /// **The reader's own conditions** — the filter's words, as the engine
    /// reads them.
    ///
    /// ⇒ ⇒ **The values are bound** ⇒ ⇒ — the key is the only thing that
    /// goes into the statement as a literal ⇒ ⇒ ⇒ — and it was checked
    /// before it got there ⇒ ⇒ ⇒.
    ///
    /// ⇒ ⇒ **The columns are named with their table** ⇒ ⇒ — the facet joins
    /// the resource's table ⇒ ⇒ ⇒ — and both have the maps ⇒ ⇒ ⇒ — so the
    /// condition says which one it means ⇒ ⇒ ⇒.
    pub fn conditions(
        &mut self,
        conditions: &[crate::service::otel_filter::Condition],
        qualifier: &str,
        signal: crate::service::otel_filter::Signal,
        dialect: &dyn Dialect,
    ) {
        let mut named: Vec<crate::service::otel_filter::Condition> = Vec::with_capacity(conditions.len());
        for condition in conditions {
            let number = matches!(condition, crate::service::otel_filter::Condition::Number { .. });
            let expr = expr_of(signal, condition.key(), number, qualifier, dialect);
            named.push(condition.with_expr(&expr));
        }
        if let Some(clause) = crate::service::otel_filter::clause(&named, dialect, &mut self.values) {
            self.clauses.push(clause);
        }
    }

    /// Add a condition on a text.
    fn push_text(&mut self, column: &str, value: &str, dialect: &dyn Dialect) {
        self.clauses.push(format!(
            "{column} = {}",
            dialect.placeholder(self.values.len() + 1)
        ));
        self.values.push(Param::Text(value.to_string()));
    }

    /// Add a condition on a moment.
    ///
    /// **The condition is on the column** ⇒ ⇒ — the nanoseconds are turned
    /// into the engine's own moment on the other side of the comparison ⇒ ⇒
    /// ⇒ — so the engine still prunes with its own key (or its own index)
    /// ⇒ ⇒ ⇒.
    fn push_time(&mut self, column: &str, op: &str, value: i64, dialect: &dyn Dialect) {
        let placeholder = dialect.placeholder(self.values.len() + 1);
        self.clauses
            .push(format!("{column} {op} {}", dialect.ns_moment(&placeholder)));
        self.values.push(Param::Int(value));
    }

    /// The SQL condition.
    pub fn clause(&self) -> String {
        self.clauses.join(" AND ")
    }

    /// The parameters, in order.
    pub fn values(&self) -> &[Param] {
        &self.values
    }
}

/// **The counts per resource** — the overview's first screen.
///
/// ⇒ ⇒ **An error is a severity of 17 or more** ⇒ ⇒ — OTel's own numbers
/// ⇒ ⇒ ⇒ — and the count is the count of a case, which every engine reads
/// the same way ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The overview is three statements and a fold** ⇒ ⇒ — the counts per
/// resource, the counts per bucket and the counts per severity ⇒ ⇒ ⇒ — and
/// the totals are the per-resource counts, added up here ⇒ ⇒ ⇒. ⇒ ⇒ It is
/// not one statement with grouping sets ⇒ ⇒ — SQLite has no grouping sets
/// ⇒ ⇒ ⇒ — and the fold is in one place ⇒ ⇒ (see
/// [`crate::service::otel::OtelOverview::totals`]) ⇒ ⇒ ⇒ — so the four engines give
/// the same numbers ⇒ ⇒ ⇒.
pub fn otel_overview_resources(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_log");
    let filters = OtelFilters::window(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT resource_id,
                COUNT(*) AS logs,
                COUNT(CASE WHEN severity_number >= {error} THEN 1 END) AS errors
         FROM {source} WHERE {where_clause}
         GROUP BY resource_id
         ORDER BY logs DESC, resource_id ASC",
        error = crate::service::otel::ERROR_SEVERITY,
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The counts per resource, per bucket** — the overview's chart.
pub fn otel_overview_buckets(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_log");
    let filters = OtelFilters::window(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT resource_id, {bucket} AS at_nanos,
                COUNT(*) AS logs,
                COUNT(CASE WHEN severity_number >= {error} THEN 1 END) AS errors
         FROM {source} WHERE {where_clause}
         GROUP BY resource_id, at_nanos
         ORDER BY at_nanos ASC, resource_id ASC",
        bucket = dialect.ns_bucket(&dialect.epoch_ns(&table.qualifier, "timestamp"), query.bucket_nanos),
        error = crate::service::otel::ERROR_SEVERITY,
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The counts per severity** — the overview's second screen.
pub fn otel_overview_severity(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_log");
    let filters = OtelFilters::window(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT severity_number, MAX(severity_text) AS severity_text, COUNT(*) AS logs
         FROM {source} WHERE {where_clause}
         GROUP BY severity_number
         ORDER BY logs DESC, severity_number ASC",
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The expression of an attribute's value** ⇒ ⇒ — the record's own map, or
/// a column of its own ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The resource's own table is in it too** ⇒ ⇒ — the service's name
/// and the pod's name are the resource's attributes ⇒ ⇒ ⇒ — and not the
/// record's ⇒ ⇒ ⇒ — so the value is the record's own, or the resource's ⇒
/// ⇒ ⇒.
fn value_of(
    signal: crate::service::otel_filter::Signal,
    attribute: &str,
    qualifier: &str,
    dialect: &dyn Dialect,
) -> String {
    // **A field of the record** ⇒ ⇒ — the event's name is one ⇒ ⇒ ⇒ — and
    // it is a column and not a map ⇒ ⇒ ⇒.
    if let Some(column) = crate::service::otel_filter::column_of(signal, attribute) {
        return format!("{qualifier}.{column}");
    }
    match crate::service::otel_filter::map_of(signal, attribute) {
        Some("attrs_number") => format!(
            "COALESCE({}, {})",
            dialect.attr_number(&format!("{qualifier}.attrs_number"), attribute),
            dialect.attr_number("r.attrs_number", attribute),
        ),
        _ => format!(
            "COALESCE({}, {})",
            dialect.attr_text(&format!("{qualifier}.attrs_string"), attribute),
            dialect.attr_text("r.attrs_string", attribute),
        ),
    }
}

/// **The expression of a condition's value** ⇒ ⇒ — the map of the table the
/// condition is about ⇒ ⇒ ⇒ — or a column of its own ⇒ ⇒ ⇒.
fn expr_of(
    signal: crate::service::otel_filter::Signal,
    key: &str,
    number: bool,
    qualifier: &str,
    dialect: &dyn Dialect,
) -> String {
    if let Some(column) = crate::service::otel_filter::column_of(signal, key) {
        return format!("{qualifier}.{column}");
    }
    if number {
        dialect.attr_number(&format!("{qualifier}.attrs_number"), key)
    } else {
        dialect.attr_text(&format!("{qualifier}.attrs_string"), key)
    }
}

/// **The facet of an attribute** — the values, and how many records carry
/// each one.
///
/// ⇒ ⇒ **Only the white list may be grouped by** ⇒ ⇒ — and the list says
/// which map the value is in ⇒ ⇒ ⇒ (see [`crate::service::otel_filter::map_of`]) ⇒
/// ⇒ ⇒.
///
/// ⇒ ⇒ **The records without the attribute are not a group** ⇒ ⇒ — they
/// have no value to group by ⇒ ⇒ ⇒ — and saying so would put a row in the
/// answer that says nothing ⇒ ⇒ ⇒.
pub fn otel_facet(
    query: &OtelQuery,
    signal: crate::service::otel_filter::Signal,
    attribute: &str,
    dialect: &dyn Dialect,
) -> Statement {
    use crate::service::otel_filter::Signal;
    let (name, moment) = match signal {
        Signal::Logs => ("otel_log", "timestamp"),
        Signal::Traces => ("otel_span", "start_timestamp"),
        Signal::Metrics => ("otel_metric", "timestamp"),
        Signal::Profiles => ("otel_profile", "start_timestamp"),
    };
    let table = dialect.otel_table(&query.org_id, name);
    let mut filters = OtelFilters::window_at(query, &table.qualifier, moment, dialect);
    // **The reader's own conditions** ⇒ ⇒ — the facet is asked the same
    // question as the page of records ⇒ ⇒ ⇒.
    filters.conditions(&query.conditions, &table.qualifier, signal, dialect);
    // **The value of the attribute** ⇒ ⇒ — in the map the white list says ⇒
    // ⇒ ⇒.
    //
    // ⇒ ⇒ **And the resource's own table is joined in** ⇒ ⇒ — the service's
    // name and the pod's name are the resource's attributes ⇒ ⇒ ⇒ — and not
    // the record's ⇒ ⇒ ⇒ — so the value is the record's own, or the
    // resource's ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ **The join is a left one** ⇒ ⇒ — a record whose resource is not
    // there is still a record ⇒ ⇒ ⇒ — and the count would be wrong if it
    // were dropped ⇒ ⇒ ⇒.
    // ⇒ ⇒ **The value is always a text** ⇒ ⇒ — and even when every row has
    // none of it ⇒ ⇒ ⇒ — because an engine types a column of nothing as
    // null ⇒ ⇒ ⇒ — and a reader cannot read that as a text ⇒ ⇒ ⇒.
    let value = dialect.as_text(&value_of(signal, attribute, &table.qualifier, dialect));
    let resource = dialect.otel_table(&query.org_id, "otel_resource");
    let sql = format!(
        "SELECT {value} AS value, COUNT(*) AS records
         FROM {source} LEFT JOIN {resource} AS r \
              ON r.resource_id = {qualifier}.resource_id AND r.org_id = {qualifier}.org_id
         WHERE {where_clause} AND {value} IS NOT NULL
         GROUP BY value
         ORDER BY records DESC, value ASC
         LIMIT {limit}",
        source = table.source,
        resource = resource.source,
        qualifier = table.qualifier,
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The traces of a window** — the chains, and what is known about each.
///
/// ⇒ ⇒ **The reader does not have to know the trace's id** ⇒ ⇒ — that is the
/// whole point of the search ⇒ ⇒ ⇒ — so the answer is a list of the chains
/// with their names, their services and how many of them failed ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The cluster is the service and the environment** ⇒ ⇒ — the entity
/// the trace belongs to ⇒ ⇒ ⇒ — and the resource's table is joined in for
/// them ⇒ ⇒ ⇒ — because they are the resource's attributes ⇒ ⇒ ⇒.
pub fn otel_traces(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_span");
    let resource = dialect.otel_table(&query.org_id, "otel_resource");
    let mut filters = OtelFilters::window_at(query, &table.qualifier, "start_timestamp", dialect);
    // **The reader's own conditions** ⇒ ⇒ — the filter's words ⇒ ⇒ ⇒.
    filters.conditions(
        &query.conditions,
        &table.qualifier,
        crate::service::otel_filter::Signal::Traces,
        dialect,
    );

    // **The cluster's names** ⇒ ⇒ — the record's own, or the resource's ⇒
    // ⇒ ⇒.
    let cluster = |name: &str| -> String {
        format!(
            "COALESCE({}, {})",
            dialect.attr_text(&format!("{}.attrs_string", table.qualifier), name),
            dialect.attr_text("r.attrs_string", name),
        )
    };
    // ⇒ ⇒ **The names are always texts** ⇒ ⇒ — and even when every row has
    // none of them ⇒ ⇒ ⇒ — because an engine types a column of nothing as
    // null ⇒ ⇒ ⇒ — and a reader cannot read that as a text ⇒ ⇒ ⇒.
    let service = dialect.as_text(&cluster("service.name"));
    let environment = dialect.as_text(&cluster("deployment.environment"));
    // **The cluster narrows the search** ⇒ ⇒ — the service and the
    // environment the reader is looking at ⇒ ⇒ ⇒.
    if let Some(name) = query.cluster_service.as_ref().filter(|n| !n.is_empty()) {
        filters.push_text(&service, name, dialect);
    }
    if let Some(name) = query
        .cluster_environment
        .as_ref()
        .filter(|n| !n.is_empty())
    {
        filters.push_text(&environment, name, dialect);
    }

    // **The parent of a span** — the column it is in, written out before the
    // statement is built (a format! inside a format!'s arguments is a format!
    // nobody can read).
    let parent = format!("{}.parent_span_id", table.qualifier);
    let sql = format!(
        "SELECT trace_id,
                {service} AS service,
                {environment} AS environment,
                COALESCE(MIN(CASE WHEN {parent} IS NULL THEN name END), MIN(name)) AS name,
                MIN({start}) AS started,
                MAX({end}) AS ended,
                COUNT(*) AS spans,
                COUNT(CASE WHEN status_code = {error} THEN 1 END) AS errors
         FROM {source} LEFT JOIN {resource} AS r \
              ON r.resource_id = {qualifier}.resource_id AND r.org_id = {qualifier}.org_id
         WHERE {where_clause}
         GROUP BY trace_id, service, environment
         ORDER BY started DESC
         LIMIT {limit}",
        service = service,
        environment = environment,
        parent = parent,
        start = dialect.epoch_ns(&table.qualifier, "start_timestamp"),
        end = dialect.epoch_ns(&table.qualifier, "end_timestamp"),
        error = crate::service::otel::ERROR_STATUS,
        source = table.source,
        resource = resource.source,
        qualifier = table.qualifier,
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The page of log records** — the newest first.
///
/// ⇒ ⇒ **The moments are counted in the statement** ⇒ ⇒ — the nanoseconds
/// are the same number in every engine ⇒ ⇒ ⇒ — so a row reads back the same
/// way wherever it was written ⇒ ⇒ ⇒.
pub fn otel_log_page(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_log");
    let filters = OtelFilters::logs(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT resource_id, scope_name, scope_version, {at} AS timestamp, {observed} AS observed_timestamp,
                severity_number, severity_text, body, trace_id, span_id, flags,
                attrs_string, attrs_number, attrs_date, state, state_from, state_to, comment,
                event_name, dropped_attributes_count
         FROM {source} WHERE {where_clause}
         ORDER BY {at} DESC
         LIMIT {limit}",
        at = dialect.epoch_ns(&table.qualifier, "timestamp"),
        observed = dialect.epoch_ns(&table.qualifier, "observed_timestamp"),
        source = table.source,
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The page of spans** — the chain of one trace, the earliest first.
///
/// ⇒ ⇒ **The moments are counted in the statement** ⇒ ⇒ — the same as the
/// log page's ⇒ ⇒ ⇒ — so a row reads back the same way wherever it was
/// written ⇒ ⇒ ⇒ ⇒.
pub fn otel_span_page(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_span");
    let filters = OtelFilters::spans(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT resource_id, scope_name, scope_version, trace_id, span_id, parent_span_id, name, kind,
                {start} AS start_timestamp, {end} AS end_timestamp,
                status_code, status_message, flags,
                dropped_attributes_count, dropped_events_count, dropped_links_count, trace_state,
                events, links, attrs_string, attrs_number, attrs_date
         FROM {source} WHERE {where_clause}
         ORDER BY {start} ASC
         LIMIT {limit}",
        start = dialect.epoch_ns(&table.qualifier, "start_timestamp"),
        end = dialect.epoch_ns(&table.qualifier, "end_timestamp"),
        source = table.source,
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The page of profiles** — the newest first.
///
/// ⇒ ⇒ **The moment of a profile is when it was taken** ⇒ ⇒ — the profile's
/// own `start_timestamp` ⇒ ⇒ ⇒ — and the moments are counted in the
/// statement ⇒ ⇒ (the same as the log page's) ⇒ ⇒ ⇒.
pub fn otel_profiles_page(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_profile");
    let filters = OtelFilters::window_at(query, &table.qualifier, "start_timestamp", dialect);
    let sql = format!(
        "SELECT resource_id, scope_name, scope_version, profile_id,
                {start} AS start_timestamp, duration_nanos, period_type, period,
                comment, sample_type, sample, profile_tables,
                original_payload_format, original_payload, dropped_attributes_count,
                attrs_string, attrs_number, attrs_date
         FROM {source} WHERE {where_clause}
         ORDER BY {start} DESC
         LIMIT {limit}",
        start = dialect.epoch_ns(&table.qualifier, "start_timestamp"),
        source = table.source,
        where_clause = filters.clause(),
        limit = query.limit.clamp(1, 1000),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The extent of the telemetry** — the first moment and the last.
///
/// ⇒ ⇒ **The window cannot say it** ⇒ ⇒ — a window with nothing in it says
/// nothing about when the data is ⇒ ⇒ ⇒ — so the extent is asked for over
/// the whole history ⇒ ⇒ ⇒ ⇒ ⇒ **⇒ ⇒ ⇒ ⇒ ⇒ ⇒** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn otel_extent(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_log");
    let filters = OtelFilters::org(query, dialect);
    let sql = format!(
        "SELECT MIN({at}) AS start_nanos, MAX({at}) AS end_nanos \
         FROM {source} WHERE {where_clause}",
        at = dialect.epoch_ns(&table.qualifier, "timestamp"),
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The series of one metric** — the points of every bucket.
///
/// **The series are the resource and the attribute** ⇒ ⇒ — the resource is a
/// plain column and portable ⇒ ⇒ ⇒; the attribute is the one thing that is
/// not ⇒ ⇒ (see [`Dialect::attr_value`]) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The histogram's point carries a distribution, not a number** ⇒ ⇒ —
/// so the point's own count, sum, min and max are used ⇒ ⇒ ⇒: a bucket's
/// count is the number of **observations** it holds, its sum their **total**,
/// and its min and max their **extremes** ⇒ ⇒ ⇒. ⇒ ⇒ A gauge's point is one
/// observation, so the same four numbers say the same thing there ⇒ ⇒ ⇒.
pub fn otel_metric_series(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_metric");
    let mut filters = OtelFilters::window(query, &table.qualifier, dialect);
    filters.push_text(
        "name",
        query.metric_name.as_deref().unwrap_or_default(),
        dialect,
    );
    // **The key of the series** ⇒ ⇒ — the value of the attribute the reader
    // asked for ⇒ ⇒ ⇒; the empty string when there is none ⇒ ⇒ ⇒.
    let key = match query.group_by.as_deref().filter(|g| !g.is_empty()) {
        Some(group) => dialect.attr_value("attrs_string", group),
        None => "''".to_string(),
    };
    let sql = format!(
        "SELECT {bucket} AS at_nanos, resource_id, {key} AS series_key,
                MAX(kind) AS kind, MAX(unit) AS unit,
                CAST(SUM(COALESCE(count, 1)) AS BIGINT) AS observations,
                SUM(COALESCE(sum, value)) AS total,
                MIN(COALESCE(min, value)) AS smallest,
                MAX(COALESCE(max, value)) AS largest,
                MAX(exemplars) AS exemplars
         FROM {source} WHERE {where_clause}
         GROUP BY at_nanos, resource_id, series_key
         ORDER BY at_nanos ASC, resource_id ASC, series_key ASC",
        bucket = dialect.ns_bucket(&dialect.epoch_ns(&table.qualifier, "timestamp"), query.bucket_nanos),
        key = key,
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// **The names of the metrics** — over the window.
pub fn otel_metric_names(query: &OtelQuery, dialect: &dyn Dialect) -> Statement {
    let table = dialect.otel_table(&query.org_id, "otel_metric");
    let filters = OtelFilters::window(query, &table.qualifier, dialect);
    let sql = format!(
        "SELECT name, MAX(kind) AS kind, MAX(unit) AS unit,
                COUNT(*) AS points, {resources} AS resources
         FROM {source} WHERE {where_clause}
         GROUP BY name
         ORDER BY points DESC, name ASC",
        resources = dialect.count_distinct("resource_id"),
        source = table.source,
        where_clause = filters.clause(),
    );
    Statement::of(sql, filters.values().to_vec())
}

/// The raw rows of a website — the deep read.
///
/// The field-level check reads the rows as they are stored, so the columns it
/// asks for are the shared list (see [`crate::service::row::EVENT_COLUMNS`]).
pub fn event_rows(website_id: &str, dialect: &dyn Dialect) -> Statement {
    let sql = format!(
        "SELECT {columns} FROM {table} WHERE website_id = {website} ORDER BY event_id ASC",
        columns = crate::service::row::EVENT_COLUMNS
            .split(", ")
            .map(|column| {
                if column == "event_id" {
                    dialect.event_id_text(column)
                } else {
                    column.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
        table = dialect.event_table(website_id),
        website = dialect.placeholder(1),
    );
    Statement::of(sql, vec![Param::Text(website_id.to_string())])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::storage::TimeRange;

    /// A dialect that numbers its placeholders — the one PostgreSQL uses.
    struct Numbered;

    impl Dialect for Numbered {
        fn event_id_text(&self, expr: &str) -> String {
            expr.to_string()
        }

        fn placeholder(&self, n: usize) -> String {
            format!("${n}")
        }
        fn epoch_us(&self, expr: &str) -> String {
            expr.to_string()
        }
        fn greatest(&self, a: &str, b: &str) -> String {
            format!("GREATEST({a}, {b})")
        }
        fn cast_double(&self, expr: &str) -> String {
            format!("CAST({expr} AS DOUBLE PRECISION)")
        }
        fn bucket(&self, granularity: Granularity, expr: &str) -> String {
            format!("bucket({granularity:?}, {expr})")
        }
        fn event_table(&self, _website_id: &str) -> String {
            "event".to_string()
        }
        fn revenue_table(&self, _website_id: &str) -> String {
            "revenue".to_string()
        }
        fn otel_table(&self, _org_id: &str, table: &str) -> OtelTable {
            OtelTable::named(table)
        }
        fn epoch_ns(&self, qualifier: &str, column: &str) -> String {
            format!("{qualifier}.{column}")
        }
        fn ns_moment(&self, expr: &str) -> String {
            expr.to_string()
        }
        fn ns_bucket(&self, expr: &str, width: i64) -> String {
            format!("(({expr} / {width}) * {width})")
        }
        fn attr_value(&self, column: &str, key: &str) -> String {
            format!("{column} ->> '{key}'")
        }
        fn attr_text(&self, column: &str, key: &str) -> String {
            format!("{column} ->> '{key}'")
        }
        fn attr_number(&self, column: &str, key: &str) -> String {
            format!(
                "CASE WHEN jsonb_typeof({column} -> '{key}') = 'number' \
                 THEN ({column} -> '{key}')::double precision END"
            )
        }
        fn attr_contains(&self, column: &str, key: &str, placeholder: &str) -> String {
            format!("strpos(lower({column} ->> '{key}'), {placeholder}) > 0")
        }
        fn as_text(&self, expr: &str) -> String {
            format!("CAST({expr} AS TEXT)")
        }
        fn contains_text(&self, column: &str, placeholder: &str) -> String {
            format!("strpos(lower({column}), {placeholder}) > 0")
        }
    }

    #[test]
    fn the_placeholders_are_numbered_in_order() {
        let mut query = ReportQuery::new("site-1", TimeRange::last_days(7));
        query.dimensions.url = Some("/pricing".to_string());
        query.dimensions.browser = Some("Chrome".to_string());

        let filters = Filters::logs(&query, &Numbered);
        assert_eq!(
            filters.clause(),
            "website_id = $1 AND created_at >= $2 AND created_at < $3 AND url_path = $4 AND browser = $5"
        );
        assert_eq!(filters.values().len(), 5);
    }

    #[test]
    fn an_empty_dimension_is_not_a_condition() {
        let mut query = ReportQuery::new("site-1", TimeRange::last_days(7));
        query.dimensions.url = Some(String::new());
        query.dimensions.referrer = Some("https://example.com".to_string());

        let filters = Filters::logs(&query, &Numbered);
        assert_eq!(
            filters.clause(),
            "website_id = $1 AND created_at >= $2 AND created_at < $3 AND referrer_domain = $4"
        );
        assert_eq!(filters.values().len(), 4);
    }

    #[test]
    fn the_placeholders_stay_contiguous() {
        let query = ReportQuery::new("site-1", TimeRange::last_days(7));
        let filters = Filters::logs(&query, &Numbered);
        assert_eq!(
            filters.clause(),
            "website_id = $1 AND created_at >= $2 AND created_at < $3"
        );
        assert_eq!(filters.values().len(), 3);
    }

    #[test]
    fn the_buckets_follow_the_window() {
        let window = |days: i64| {
            let end = chrono::NaiveDate::from_ymd_opt(2026, 12, 13)
                .unwrap()
                .and_hms_opt(0, 0, 0)
                .unwrap();
            TimeRange {
                start: end - chrono::Duration::days(days),
                end,
            }
        };
        // **The longer the window, the fewer the buckets** ⇒ ⇒ ⇒.
        assert_eq!(granularity_for(&window(2)), Granularity::Hour);
        assert_eq!(granularity_for(&window(3)), Granularity::Day);
        assert_eq!(granularity_for(&window(90)), Granularity::Day);
        assert_eq!(granularity_for(&window(91)), Granularity::Week);
        assert_eq!(granularity_for(&window(730)), Granularity::Week);
        assert_eq!(granularity_for(&window(731)), Granularity::Month);
    }

    #[test]
    fn the_marked_traffic_is_numbered_after_the_rest() {
        let query = ReportQuery::new("site-1", TimeRange::last_days(7));
        let filters = Filters::new(&query, &Numbered);
        // The website, the two moments, and then one placeholder per marker.
        let markers = crate::service::storage::marker_tags().len();
        assert_eq!(filters.values().len(), 3 + markers);
        assert!(filters.clause().contains(&format!("tag <> ${}", 4)));
    }
}
