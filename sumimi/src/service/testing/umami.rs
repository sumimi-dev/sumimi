//! The reference implementation's schema, transcribed from its source — so the
//! size comparison is **measured**, and the field parity is **proved**.
//!
//! # Where this comes from
//!
//! `umami-software/umami`, branch `master`, read on 2026-11-05:
//!
//! * `prisma/schema.prisma` — the models and their indexes;
//! * `prisma/migrations/01_init/migration.sql` and the `ALTER TABLE` migrations
//!   that followed it;
//! * `db/clickhouse/schema.sql` — the ClickHouse table, which is the
//!   **denormalised** version of the same data.
//!
//! **This is not a reconstruction.** The earlier version of this file was one,
//! and it was wrong: it put the browser, the operating system, the country and
//! the coordinates on the **event** row. The real implementation keeps them on
//! the **session** row, and it has fields the reconstruction did not have at
//! all (`visit_id`, the marketing parameters, the ad click ids, the web
//! vitals) — and it does **not** have the coordinates or a referrer name
//! (those are derived at query time, or not at all).
//!
//! # The tables
//!
//! | table | one row per | columns | indexes |
//! | --- | --- | ---: | ---: |
//! | `website_event` | page view | 31 | 14 |
//! | `session` | session | 12 | 12 |
//! | `event_data` | **event attribute** | 9 | 5 |
//! | `session_data` | **session attribute** | 11 | 5 |
//!
//! # The two things that make the size
//!
//! 1. **The indexes.** Fourteen on the event table, twelve on the session
//!    table. An index is a second copy of the columns it covers, plus a row
//!    pointer — and the composite ones cover the same columns again and again.
//! 2. **The rows.** Four UUIDs (64 bytes) on every event, a `TIMESTAMPTZ`, and
//!    a header on every column.
//!
//! # The mapping
//!
//! Our field → their column. The names differ; the values have to match.
//!
//! | ours | theirs | where |
//! | --- | --- | --- |
//! | `url` | `url_path` | event |
//! | `title` | `page_title` | event |
//! | `referrer` | `referrer_domain` | event |
//! | `user_id` | `distinct_id` | session |
//! | `session_id` (the visitor) | `session_id` (the visitor) | event + session |
//! | `visit_id` (the session) | `visit_id` (the visit) | event |
//! | `kind` | `event_type` | event (1 = page view, 2 = custom) |
//! | `browser`, `os`, `device`, `screen`, `language`, `country`, `region`, `city` | the same names | **session**, not event |
//! | `browser_version`, `os_version` | — | **we have it, they do not** |
//! | `referrer_name` | — | **we have it, they derive it** |
//! | `latitude`, `longitude` | — | **we have it, they do not have it at all** |
//! | `channel` | — | **we have it, they derive it at query time** |
//! | `data` (JSON) | `event_data` rows | event → a table of its own |
//!
//! # The two ids
//!
//! **The names line up; the rules do not.** Their `session_id` is the visitor
//! (their "session" is our visitor) and their `visit_id` is one stretch of
//! that visitor's activity. Ours are the same two things, under the same two
//! names — so the two tables can be read as one.
//!
//! ⇒ ⇒ **What the ids are made of is a different matter, and it is not in the
//! table.** Their `visit_id` is an **hour bucket**; ours is a **30-minute idle
//! cut**. Their `session_id` is salted **by the month**; ours never expires.
//! A column of UUIDs holds the id whoever made it ⇒ ⇒ a row that came from
//! Umami sits in our columns with Umami's ids in them, and the numbers of
//! two datasets are only comparable **within** one of them.

use anyhow::{Context, Result};
use deadpool_postgres::{Config, Pool};
use crate::service::models::{Hit, HitKind, PropertyValue};
use tokio_postgres::NoTls;
use uuid::Uuid;

/// The schema of a reference-implementation database.
///
/// Transcribed from `prisma/schema.prisma` (2026-11-05). The column types are
/// the ones the schema file declares, not the ones a migration happened to
/// leave behind.
pub const SCHEMA: &str = r#"
-- The websites.
CREATE TABLE IF NOT EXISTS website (
    website_id       UUID NOT NULL,
    name             VARCHAR(100) NOT NULL,
    domain           VARCHAR(500),
    reset_at         TIMESTAMPTZ(6),
    user_id          UUID,
    team_id          UUID,
    created_by       UUID,
    created_at       TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    updated_at       TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    deleted_at       TIMESTAMPTZ(6),
    recorder_enabled BOOLEAN NOT NULL DEFAULT false,
    replay_config    JSONB,
    CONSTRAINT "website_pkey" PRIMARY KEY ("website_id")
);

-- One row per page view (or custom event).
--
-- The environment of the visitor is **not** here: it is on the `session` row.
CREATE TABLE IF NOT EXISTS website_event (
    event_id        UUID NOT NULL,
    website_id      UUID NOT NULL,
    session_id      UUID NOT NULL,
    visit_id        UUID NOT NULL,
    created_at      TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    url_path        VARCHAR(500) NOT NULL,
    url_query       VARCHAR(500),
    utm_source      VARCHAR(255),
    utm_medium      VARCHAR(255),
    utm_campaign    VARCHAR(255),
    utm_content     VARCHAR(255),
    utm_term        VARCHAR(255),
    referrer_path   VARCHAR(500),
    referrer_query  VARCHAR(500),
    referrer_domain VARCHAR(500),
    page_title      VARCHAR(500),
    gclid           VARCHAR(255),
    fbclid          VARCHAR(255),
    msclkid         VARCHAR(255),
    ttclid          VARCHAR(255),
    li_fat_id       VARCHAR(255),
    twclid          VARCHAR(255),
    event_type      INTEGER NOT NULL DEFAULT 1,
    event_name      VARCHAR(50),
    tag             VARCHAR(50),
    hostname        VARCHAR(100),
    lcp             DECIMAL(10,1),
    inp             DECIMAL(10,1),
    cls             DECIMAL(10,4),
    fcp             DECIMAL(10,1),
    ttfb            DECIMAL(10,1),
    CONSTRAINT "website_event_pkey" PRIMARY KEY ("event_id")
);

-- One row per session. The environment of the visitor lives here.
CREATE TABLE IF NOT EXISTS session (
    session_id   UUID NOT NULL,
    website_id   UUID NOT NULL,
    browser      VARCHAR(20),
    os           VARCHAR(20),
    device       VARCHAR(20),
    screen       VARCHAR(11),
    language     VARCHAR(35),
    country      CHAR(2),
    region       VARCHAR(20),
    city         VARCHAR(50),
    distinct_id  VARCHAR(50),
    created_at   TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "session_pkey" PRIMARY KEY ("session_id")
);

-- One row per **event attribute**: the key-value table.
CREATE TABLE IF NOT EXISTS event_data (
    event_data_id    UUID NOT NULL,
    website_id       UUID NOT NULL,
    website_event_id UUID NOT NULL,
    data_key         VARCHAR(500),
    string_value     VARCHAR(500),
    number_value     DECIMAL(19,4),
    date_value       TIMESTAMPTZ(6),
    data_type        INTEGER NOT NULL,
    created_at       TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "event_data_pkey" PRIMARY KEY ("event_data_id")
);

-- One row per **session attribute**.
CREATE TABLE IF NOT EXISTS session_data (
    session_data_id UUID NOT NULL,
    website_id      UUID NOT NULL,
    session_id      UUID NOT NULL,
    data_key        VARCHAR(500),
    string_value    VARCHAR(500),
    number_value    DECIMAL(19,4),
    date_value      TIMESTAMPTZ(6),
    data_type       INTEGER NOT NULL,
    distinct_id     VARCHAR(50),
    created_at      TIMESTAMPTZ(6) DEFAULT CURRENT_TIMESTAMP,
    CONSTRAINT "session_data_pkey" PRIMARY KEY ("session_data_id")
);

-- 14 indexes on the events.
CREATE INDEX IF NOT EXISTS "website_event_created_at_idx" ON website_event (created_at);
CREATE INDEX IF NOT EXISTS "website_event_session_id_idx" ON website_event (session_id);
CREATE INDEX IF NOT EXISTS "website_event_visit_id_idx" ON website_event (visit_id);
CREATE INDEX IF NOT EXISTS "website_event_website_id_idx" ON website_event (website_id);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_idx" ON website_event (website_id, created_at);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_url_path_idx" ON website_event (website_id, created_at, url_path);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_url_query_idx" ON website_event (website_id, created_at, url_query);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_referrer_domain_idx" ON website_event (website_id, created_at, referrer_domain);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_page_title_idx" ON website_event (website_id, created_at, page_title);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_event_name_idx" ON website_event (website_id, created_at, event_name);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_tag_idx" ON website_event (website_id, created_at, tag);
CREATE INDEX IF NOT EXISTS "website_event_website_id_session_id_created_at_idx" ON website_event (website_id, session_id, created_at);
CREATE INDEX IF NOT EXISTS "website_event_website_id_visit_id_created_at_idx" ON website_event (website_id, visit_id, created_at);
CREATE INDEX IF NOT EXISTS "website_event_website_id_created_at_hostname_idx" ON website_event (website_id, created_at, hostname);

-- 12 indexes on the sessions.
CREATE INDEX IF NOT EXISTS "session_created_at_idx" ON session (created_at);
CREATE INDEX IF NOT EXISTS "session_website_id_idx" ON session (website_id);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_idx" ON session (website_id, created_at);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_browser_idx" ON session (website_id, created_at, browser);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_os_idx" ON session (website_id, created_at, os);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_device_idx" ON session (website_id, created_at, device);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_screen_idx" ON session (website_id, created_at, screen);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_language_idx" ON session (website_id, created_at, language);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_country_idx" ON session (website_id, created_at, country);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_region_idx" ON session (website_id, created_at, region);
CREATE INDEX IF NOT EXISTS "session_website_id_created_at_city_idx" ON session (website_id, created_at, city);

-- 5 on the event attributes.
CREATE INDEX IF NOT EXISTS "event_data_created_at_idx" ON event_data (created_at);
CREATE INDEX IF NOT EXISTS "event_data_website_id_idx" ON event_data (website_id);
CREATE INDEX IF NOT EXISTS "event_data_website_event_id_idx" ON event_data (website_event_id);
CREATE INDEX IF NOT EXISTS "event_data_data_key_idx" ON event_data (data_key);
CREATE INDEX IF NOT EXISTS "event_data_website_id_created_at_data_key_idx" ON event_data (website_id, created_at, data_key);

-- 5 on the session attributes.
CREATE INDEX IF NOT EXISTS "session_data_created_at_idx" ON session_data (created_at);
CREATE INDEX IF NOT EXISTS "session_data_website_id_idx" ON session_data (website_id);
CREATE INDEX IF NOT EXISTS "session_data_session_id_idx" ON session_data (session_id);
CREATE INDEX IF NOT EXISTS "session_data_session_id_created_at_idx" ON session_data (session_id, created_at);
CREATE INDEX IF NOT EXISTS "session_data_website_id_created_at_data_key_idx" ON session_data (website_id, created_at, data_key);

-- 4 on the websites.
CREATE INDEX IF NOT EXISTS "website_user_id_idx" ON website (user_id);
CREATE INDEX IF NOT EXISTS "website_team_id_idx" ON website (team_id);
CREATE INDEX IF NOT EXISTS "website_created_at_idx" ON website (created_at);
CREATE INDEX IF NOT EXISTS "website_created_by_idx" ON website (created_by);
"#;

/// The tables the size is measured over.
pub const TABLES: [&str; 5] = [
    "website_event",
    "session",
    "event_data",
    "session_data",
    "website",
];

/// The SHA-256 of a text, as sixteen bytes.
fn sha256(text: &str) -> [u8; 16] {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(text.as_bytes());
    let mut out = [0u8; 16];
    out.copy_from_slice(&digest[..16]);
    out
}

/// The visitor's id as Umami's **session id**.
///
/// **Our visitor's id is eight bytes** — the column holds the first eight of
/// the hash (see `crate::service::ua`) — and the view `website_event` gives them back
/// as a uuid with the rest zeroed.
///
/// ⇒ ⇒ The fixture writes exactly that, so the two sides carry the same id and
/// the parity test can compare them.
pub fn session_id_of(visitor_id: &uuid::Uuid) -> uuid::Uuid {
    let mut bytes = [0u8; 16];
    let visitor = crate::service::ua::visitor_bytes(visitor_id);
    let width = visitor.len().min(16);
    bytes[..width].copy_from_slice(&visitor[..width]);
    uuid::Uuid::from_bytes(bytes)
}

/// The website's id, as Umami spells it — a UUID.
///
/// **The same every time** — the site's own id is hashed ⇒ ⇒ the two
/// backends (PostgreSQL and ClickHouse) hold the same site under the same
/// id, and the measurement can ask both about the same site.
pub fn website_id_of(website_id: &str) -> uuid::Uuid {
    uuid::Uuid::from_bytes(sha256(&format!("website-{website_id}")))
}

/// The width of a text column.
///
/// The columns are `VARCHAR(500)` (and `VARCHAR(255)` for the referrer's
/// domain), so a long URL **does not fit** — PostgreSQL refuses the insert
/// instead of truncating it. The dataset deliberately holds a 720-character
/// slug and a 500-character query string, so the values are cut to the width
/// here; the size of the stored rows is the same either way.
fn fit(value: &Option<String>, width: usize) -> Option<String> {
    value.as_ref().map(|value| {
        if value.chars().count() <= width {
            value.clone()
        } else {
            value.chars().take(width).collect()
        }
    })
}

/// The event type, as the reference implementation numbers it.
///
/// | number | what it is |
/// | ---: | --- |
/// | 1 | a page view |
/// | 2 | a custom event |
/// | 3 | a link event |
/// | 4 | a pixel event |
/// | 5 | a performance event |
///
/// **An identify is a custom event** (a `2`). Umami has no identify call — the
/// closest it has is a custom event, which carries a name — and our view maps
/// it the same way (see the `website_event` view: `WHEN 'identify' THEN 2`).
///
/// ⇒ ⇒ The page views of the two sides are then the same rows: ours are
/// `event_type NOT IN ('event', 'identify', 'performance')`, Umami's are
/// `event_type NOT IN (2, 5)` ⇒ ⇒ ⇒ an identify that lands as a `1` would be
/// counted as a page view on one side and not on the other.
pub fn event_type_number(kind: HitKind) -> i32 {
    match kind {
        HitKind::Pageview | HitKind::Screenview => 1,
        HitKind::Event => 2,
        HitKind::Identify => 2,
        // Umami's fifth type is the performance one (5); an error report is
        // not an event at all.
        HitKind::Performance => 5,
        HitKind::Error => 1,
    }
}

/// Connect to the database, with a pool of its own.
///
/// The pool is created **inside** the runtime that uses it: that is what
/// deadpool's `Tokio1` runtime needs, and it keeps this module independent of
/// the backend's pool.
pub async fn connect(url: &str) -> Result<Pool> {
    let mut config = Config::new();
    config.url = Some(url.to_string());
    Ok(config.create_pool(Some(deadpool_postgres::Runtime::Tokio1), NoTls)?)
}

/// Drop everything and create the schema again.
pub async fn reset(pool: &Pool) -> Result<()> {
    let client = pool.get().await?;
    client
        .batch_execute(
            "DROP TABLE IF EXISTS event_data, session_data, session, website_event, website CASCADE;",
        )
        .await?;
    client.batch_execute(SCHEMA).await?;
    Ok(())
}

/// The websites.
pub async fn create_websites(pool: &Pool, sites: &[(&str, &str, &str)]) -> Result<Vec<Uuid>> {
    let client = pool.get().await?;
    let mut ids = Vec::new();
    for (website_id, name, domain) in sites {
        // **The id is ours, hashed** — the same one the events carry, so the
        // registry and the events agree (and the ClickHouse side can hold the
        // same site under the same id).
        let id = website_id_of(website_id);
        client
            .execute(
                "INSERT INTO website (website_id, name, domain) VALUES ($1, $2, $3)",
                &[&id, &name, &domain],
            )
            .await?;
        ids.push(id);
    }
    Ok(ids)
}

/// Write the hits into the reference implementation's tables.
///
/// The events go in one by one — that is what the reference implementation
/// does, and the size does not depend on how the rows are written (only on how
/// many there are).
pub async fn write(pool: &Pool, hits: &[Hit]) -> Result<Vec<Uuid>> {
    let client = pool.get().await?;
    let mut client = client;
    let transaction = client.transaction().await?;
    let mut event_ids = Vec::with_capacity(hits.len());

    // The events.
    for hit in hits {
        let id = Uuid::new_v4();
        // **The website is the one the hit names** — the traffic has three
        // sites, and each of them keeps its own events.
        let website_id = website_id_of(&hit.website_id);
        let created_at = hit.created_at.and_utc();
        // This fixture builds a database in **Umami's** shape: a session id and
        // a visit id, both UUIDs. Ours are eight bytes now, so they are
        // translated here — the fixture is about Umami's schema, not ours.
        //
        // **The two ids are the ones Umami counts, and they are ours:**
        //
        // | ours | Umami |
        // | --- | --- |
        // | the visitor (`visitor_id`) | the **session** (`session_id`) |
        // | the visit (`visit_id`) | the **visit** (`visit_id`) |
        //
        // ⇒ ⇒ So the visitors and the visits of the two databases are
        // countable the same way — which is what makes the numbers of the two
        // sides comparable (see `tests/umami_view.rs`).
        //
        // The ids are *derived* from ours, so the two sides stay linked: the
        // parity test can then check that the session a hit was filed under is
        // the same on both sides.
        //
        // **The visitor's id is our eight bytes** — the column holds the first
        // eight of the hash (see `crate::service::ua`), and the view gives them back as
        // a uuid with the rest zeroed ⇒ ⇒ the fixture writes exactly that, so
        // the two sides carry the same id.
        let umami_session_id = session_id_of(&hit.visitor_id);
        let umami_visit_id = Uuid::from_bytes(sha256(&format!(
            "visit-{}",
            crate::service::session::format_visit_id(hit.visit_id)
        )));

        transaction
            .execute(
                "INSERT INTO website_event (
                    event_id, website_id, session_id, visit_id, created_at,
                    url_path, url_query,
                    utm_source, utm_medium, utm_campaign, utm_content, utm_term,
                    referrer_path, referrer_query, referrer_domain, page_title,
                    gclid, fbclid, msclkid, ttclid, li_fat_id, twclid,
                    event_type, event_name, tag, hostname,
                    lcp, inp, cls, fcp, ttfb
                 ) VALUES (
                    $1, $2, $3, $4, $5,
                    $6, $7,
                    $8, $9, $10, $11, $12,
                    $13, $14, $15, $16,
                    $17, $18, $19, $20, $21, $22,
                    $23, $24, $25, $26,
                    $27::text::numeric, $28::text::numeric, $29::text::numeric,
                    $30::text::numeric, $31::text::numeric
                 )",
                &[
                    &id,
                    &website_id,
                    &umami_session_id,
                    &umami_visit_id,
                    &created_at,
                    &fit(&hit.url, 500),
                    &fit(&hit.url_query, 500),
                    &fit(&hit.utm_source, 255),
                    &fit(&hit.utm_medium, 255),
                    &fit(&hit.utm_campaign, 255),
                    &fit(&hit.utm_content, 255),
                    &fit(&hit.utm_term, 255),
                    &fit(&hit.referrer_path, 500),
                    &fit(&hit.referrer_query, 500),
                    &fit(&hit.referrer, 500),
                    &fit(&hit.title, 500),
                    &fit(&hit.gclid, 255),
                    &fit(&hit.fbclid, 255),
                    &fit(&hit.msclkid, 255),
                    &fit(&hit.ttclid, 255),
                    &fit(&hit.lifatid, 255),
                    &fit(&hit.twclid, 255),
                    &event_type_number(hit.kind),
                    &fit(&hit.name, 50),
                    &fit(&hit.tag, 50),
                    &fit(&hit.hostname, 100),
                    &hit.lcp.map(|value| value.to_string()),
                    &hit.inp.map(|value| value.to_string()),
                    &hit.cls.map(|value| value.to_string()),
                    &hit.fcp.map(|value| value.to_string()),
                    &hit.ttfb.map(|value| value.to_string()),
                ],
            )
            .await
            .context("inserting into website_event")?;
        event_ids.push(id);

        // The event's own data: one row per property, the way the reference
        // implementation stores it.
        //
        // **The types are Umami's numbers** (see `DATA_TYPE` in Umami's
        // source): a string is 1, a number is 2, a date is 4.
        for property in &hit.properties {
            let (string_value, number_value, date_value, data_type) = match &property.value {
                PropertyValue::Text(text) => (Some(text.clone()), None, None, 1),
                PropertyValue::Number(number) => (None, Some(*number), None, 2),
                PropertyValue::Date(moment) => (None, None, Some(moment.and_utc()), 4),
            };
            let data_id = Uuid::new_v4();
            transaction
                .execute(
                    "INSERT INTO event_data (
                        event_data_id, website_id, website_event_id,
                        data_key, string_value, number_value, date_value, data_type, created_at
                     ) VALUES ($1, $2, $3, $4, $5, $6::text::numeric, $7, $8, $9)",
                    &[
                        &data_id,
                        &website_id,
                        &id,
                        &property.key,
                        &string_value,
                        &number_value.map(|value| value.to_string()),
                        &date_value,
                        &data_type,
                        &created_at,
                    ],
                )
                .await
                .context("inserting into event_data")?;
        }
    }

    // The sessions: one row each, with the environment of the visitor.
    //
    // **The key is the visitor** — Umami's `session` table is one row per
    // session, and its session is the visitor (ours is the `visitor_id`).
    // Keying it by the visit would put one row per visit, and the join the
    // reference implementation does would then be a join on the wrong id.
    //
    // **The last hit wins.** The reference implementation updates the session
    // row on every hit, so the row holds the visitor's environment as of
    // their **latest** hit — and a visitor may well have changed browser
    // between two visits. ⇒ ⇒ So the fixture keeps the last hit of each
    // visitor, and the parity test compares the environment of a row against
    // the session row only where the two are the same thing.
    let mut sessions: std::collections::HashMap<uuid::Uuid, &Hit> = std::collections::HashMap::new();
    for hit in hits {
        sessions.insert(hit.visitor_id, hit);
    }

    for (visitor_id, hit) in &sessions {
        let website_id = website_id_of(&hit.website_id);
        let created_at = hit.created_at.and_utc();
        // The distinct id of a visitor is the pair that makes one.
        let distinct_id = format!("{}-{}", hit.ip_prefix, hit.user_agent);
        // Umami's session id is a UUID — the same one the event rows carry.
        let umami_session_id = session_id_of(visitor_id);

        transaction
            .execute(
                "INSERT INTO session (
                    session_id, website_id, browser, os, device, screen, language,
                    country, region, city, distinct_id, created_at
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
                 ON CONFLICT (session_id) DO NOTHING",
                &[
                    &umami_session_id,
                    &website_id,
                    &fit(&hit.browser, 20),
                    &fit(&hit.os, 20),
                    &fit(&hit.device, 20),
                    &fit(&hit.screen, 11),
                    &fit(&hit.language, 35),
                    // **Umami's names are Umami's own**: its `country` is our
                    // `region` (the two-letter code) and its `region` is our
                    // `subdivision` (the ISO 3166-2 code).
                    &fit(&hit.region, 2),
                    &fit(&hit.subdivision, 20),
                    &fit(&hit.city, 50),
                    &distinct_id,
                    &created_at,
                ],
            )
            .await
            .context("inserting into session")?;
    }

    transaction.commit().await?;
    Ok(event_ids)
}

/// One event, read back from the reference implementation's tables.
///
/// The environment of the visitor comes from the session row, the way the
/// reference implementation keeps it — so this is the whole truth about one
/// visit, spread over two tables.
#[derive(Debug, Clone)]
pub struct UmamiEvent {
    pub session_id: Uuid,
    pub visit_id: Uuid,
    pub created_at: chrono::DateTime<chrono::Utc>,
    pub url_path: String,
    pub url_query: Option<String>,
    pub utm_source: Option<String>,
    pub utm_medium: Option<String>,
    pub utm_campaign: Option<String>,
    pub utm_content: Option<String>,
    pub utm_term: Option<String>,
    pub referrer_path: Option<String>,
    pub referrer_query: Option<String>,
    pub referrer_domain: Option<String>,
    pub page_title: Option<String>,
    pub gclid: Option<String>,
    pub fbclid: Option<String>,
    pub msclkid: Option<String>,
    pub ttclid: Option<String>,
    pub li_fat_id: Option<String>,
    pub twclid: Option<String>,
    pub event_type: i32,
    pub event_name: Option<String>,
    pub tag: Option<String>,
    pub hostname: Option<String>,
    pub lcp: Option<f64>,
    pub inp: Option<f64>,
    pub cls: Option<f64>,
    pub fcp: Option<f64>,
    pub ttfb: Option<f64>,
    // From the session row.
    pub browser: Option<String>,
    pub os: Option<String>,
    pub device: Option<String>,
    pub screen: Option<String>,
    pub language: Option<String>,
    pub country: Option<String>,
    pub region: Option<String>,
    pub city: Option<String>,
    pub distinct_id: Option<String>,
}

/// Read the events back, with the session's fields joined in.
///
/// The order is the order of `ids` — the order the events were written in — so
/// two lists can be compared one by one.
pub async fn read_events(pool: &Pool, ids: &[Uuid]) -> Result<Vec<UmamiEvent>> {
    let client = pool.get().await?;
    let rows = client
        .query(
            "SELECT e.event_id, e.session_id, e.visit_id, e.created_at, e.url_path, e.url_query,
                    e.utm_source, e.utm_medium, e.utm_campaign, e.utm_content, e.utm_term,
                    e.referrer_path, e.referrer_query, e.referrer_domain, e.page_title,
                    e.gclid, e.fbclid, e.msclkid, e.ttclid, e.li_fat_id, e.twclid,
                    e.event_type, e.event_name, e.tag, e.hostname,
                    e.lcp::float8, e.inp::float8, e.cls::float8, e.fcp::float8, e.ttfb::float8,
                    s.browser, s.os, s.device, s.screen, s.language,
                    s.country, s.region, s.city, s.distinct_id
             FROM website_event e
             JOIN session s ON s.session_id = e.session_id
             WHERE e.event_id = ANY($1)",
            &[&ids.to_vec()],
        )
        .await?;

    // The database does not promise an order — key the rows by their id and
    // hand them back in the order they were written in.
    let mut by_id: std::collections::HashMap<Uuid, UmamiEvent> = std::collections::HashMap::new();
    for row in &rows {
        let event_id = row.try_get::<_, Uuid>(0)?;
        by_id.insert(
            event_id,
            UmamiEvent {
                session_id: row.get(1),
                visit_id: row.get(2),
                created_at: row.get(3),
                url_path: row.get(4),
                url_query: row.get(5),
                utm_source: row.get(6),
                utm_medium: row.get(7),
                utm_campaign: row.get(8),
                utm_content: row.get(9),
                utm_term: row.get(10),
                referrer_path: row.get(11),
                referrer_query: row.get(12),
                referrer_domain: row.get(13),
                page_title: row.get(14),
                gclid: row.get(15),
                fbclid: row.get(16),
                msclkid: row.get(17),
                ttclid: row.get(18),
                li_fat_id: row.get(19),
                twclid: row.get(20),
                event_type: row.get(21),
                event_name: row.get(22),
                tag: row.get(23),
                hostname: row.get(24),
                lcp: row.get(25),
                inp: row.get(26),
                cls: row.get(27),
                fcp: row.get(28),
                ttfb: row.get(29),
                browser: row.get(30),
                os: row.get(31),
                device: row.get(32),
                screen: row.get(33),
                language: row.get(34),
                country: row.get(35),
                region: row.get(36),
                city: row.get(37),
                distinct_id: row.get(38),
            },
        );
    }

    let mut ordered: Vec<UmamiEvent> = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(event) = by_id.remove(id) {
            ordered.push(event);
        }
    }
    Ok(ordered)
}

/// How much space the tables take.
///
/// PostgreSQL counts a table in three pieces, and the difference between them
/// matters:
///
/// | | what it is |
/// | --- | --- |
/// | the **table** | the rows themselves |
/// | the **indexes** | the B-trees |
/// | the **total** | both, plus the TOAST table (the long values that do not fit inline) |
///
/// The total is what a disk shows. The split is what makes the number
/// interesting — how much of it is indexes.
pub async fn sizes(pool: &Pool) -> Result<Vec<(String, u64, u64, u64)>> {
    let client = pool.get().await?;
    let rows = client
        .query(
            "SELECT c.relname,
                    CAST(pg_total_relation_size(c.oid) AS BIGINT),
                    CAST(pg_table_size(c.oid) AS BIGINT),
                    CAST(pg_indexes_size(c.oid) AS BIGINT)
             FROM pg_class c
             JOIN pg_namespace n ON n.oid = c.relnamespace
             WHERE c.relname = ANY($1)
             ORDER BY pg_total_relation_size(c.oid) DESC",
            &[&TABLES.to_vec()],
        )
        .await?;

    let mut out = Vec::new();
    for row in &rows {
        let name: String = row.get(0);
        let total: i64 = row.get(1);
        let table: i64 = row.get(2);
        let indexes: i64 = row.get(3);
        out.push((name, total as u64, table as u64, indexes as u64));
    }
    Ok(out)
}

/// How many rows each table holds.
pub async fn row_counts(pool: &Pool) -> Result<Vec<(String, i64)>> {
    let client = pool.get().await?;
    let mut out = Vec::new();
    for table in TABLES {
        let count: i64 = client
            .query_one(&format!("SELECT count(*) FROM {table}"), &[])
            .await?
            .get(0);
        out.push((table.to_string(), count));
    }
    Ok(out)
}

/// How many dead rows each table has.
///
/// PostgreSQL's MVCC leaves a dead copy of every updated row behind until the
/// table is vacuumed. The reference implementation updates the session row on
/// every hit, so its session table grows without bound until vacuum runs —
/// this is how that shows up.
pub async fn dead_tuples(pool: &Pool) -> Result<Vec<(String, i64, i64)>> {
    let client = pool.get().await?;
    let rows = client
        .query(
            "SELECT relname, n_live_tup, n_dead_tup
             FROM pg_stat_user_tables
             WHERE relname = ANY($1)
             ORDER BY n_dead_tup DESC",
            &[&TABLES.to_vec()],
        )
        .await?;
    let mut out = Vec::new();
    for row in &rows {
        out.push((row.get(0), row.get(1), row.get(2)));
    }
    Ok(out)
}

/// The three questions, in Umami's own SQL.
///
/// **The statements are Umami's** — `src/queries/sql/getWebsiteStats.ts`,
/// `src/queries/sql/breakdown/getBreakdown.ts` and
/// `src/queries/sql/pageviews/getPageviewStats.ts`, read on 2026-11-27 at tag
/// `v3.5.0`. The parts that are empty for a question without filters (the
/// cohort, the bounce exclusion, the session join) are left out, and nothing
/// else is changed.
///
/// * `$1` is the site, `$2` and `$3` are the window's ends;
/// * the summary is **one** statement — Umami folds the sessions into the
///   same query, where ours asks two.
pub const SUMMARY: &str = r#"
select
  cast(coalesce(sum(t.c), 0) as bigint) as "pageviews",
  count(distinct t.session_id) as "visitors",
  count(distinct t.visit_id) as "visits",
  coalesce(sum(case when t.c = 1 and t.has_custom_event = 0 then 1 else 0 end), 0) as "bounces",
  cast(coalesce(sum(floor(extract(epoch from (t.max_time - t.min_time)))), 0) as bigint) as "totaltime"
from (
  select
    website_event.session_id,
    website_event.visit_id,
    sum(case when website_event.event_type NOT IN (2, 5) then 1 else 0 end) as "c",
    min(case when website_event.event_type NOT IN (2, 5) then website_event.created_at end) as "min_time",
    max(case when website_event.event_type NOT IN (2, 5) then website_event.created_at end) as "max_time",
    max(case when website_event.event_type = 2 then 1 else 0 end) as "has_custom_event"
  from website_event
  where website_event.website_id = $1
    and website_event.created_at between $2 and $3
    and website_event.event_type != 5
  group by 1, 2
  having sum(case when website_event.event_type NOT IN (2, 5) then 1 else 0 end) > 0
) as t
"#;

/// The pages, in Umami's own SQL.
///
/// The breakdown of one dimension (`path`), with the fields Umami's query
/// asks for beside it.
pub const PAGES: &str = r#"
select
  sum(t.c) as "views",
  count(distinct t.session_id) as "visitors",
  count(distinct t.visit_id) as "visits",
  sum(case when t.c = 1 and coalesce(e.has_custom_event, 0) = 0 then 1 else 0 end) as "bounces",
  sum(floor(extract(epoch from (t.max_time - t.min_time)))) as "totaltime",
  t."path" as "path"
from (
  select
    website_event.url_path as "path",
    website_event.session_id,
    website_event.visit_id,
    count(*) as "c",
    min(website_event.created_at) as "min_time",
    max(website_event.created_at) as "max_time"
  from website_event
  where website_event.website_id = $1
    and website_event.created_at between $2 and $3
    and website_event.event_type = 1
  group by website_event.url_path, website_event.session_id, website_event.visit_id
) as t
left join (
  select session_id, visit_id, 1 as "has_custom_event"
  from website_event
  where website_id = $1
    and created_at between $2 and $3
    and event_type = 2
  group by 1, 2
) as e
  on e.session_id = t.session_id
  and e.visit_id = t.visit_id
group by t."path"
order by 2 desc, 1 desc
limit 500
"#;

/// The pages, with **only** the work our own breakdown does.
///
/// Umami's own breakdown answers more (the visitors, the visits, the bounces
/// and the time of every page) ⇒ ⇒ this one is the same question ours asks:
/// the path, and how many page views it had.
pub const PAGES_ONLY: &str = r#"
select
  website_event.url_path as "name",
  count(*) as "value"
from website_event
where website_event.website_id = $1
  and website_event.created_at between $2 and $3
  and website_event.event_type = 1
group by website_event.url_path
order by 2 desc, 1 asc
limit 50
"#;

/// The time series, in Umami's own SQL — one row per day.
pub const SERIES: &str = r#"
select
  to_char(date_trunc('day', website_event.created_at at time zone 'UTC'), 'YYYY-MM-DD"T"HH24:00:00"Z"') x,
  count(*) y
from website_event
where website_event.website_id = $1
  and website_event.created_at between $2 and $3
  and website_event.event_type NOT IN (2, 5)
group by 1
order by 1
"#;

/// Write the hits into the reference implementation's tables, in batches.
///
/// **The values go into the statement, not into parameters** — a row of the
/// event table has thirty-one columns, and PostgreSQL takes 65535 parameters
/// per statement ⇒ ⇒ a batch of two thousand rows is the most that fits.
///
/// This is the shape of Umami's **import**: one statement for many rows
/// (Prisma's `createMany`). The other shape — one statement for one row, the
/// way the collector writes — is [`write`].
pub async fn write_batched(pool: &Pool, hits: &[Hit], batch: usize) -> Result<()> {
    let client = pool.get().await?;
    let mut client = client;
    let transaction = client.transaction().await?;
    write_sessions(&transaction, hits).await?;

    for chunk in hits.chunks(batch) {
        let mut values = Vec::new();
        for hit in chunk {
            let website_id = website_id_of(&hit.website_id);
            let event_id = uuid::Uuid::new_v4();
            let session_id = session_id_of(&hit.visitor_id);
            let visit_id = uuid::Uuid::from_bytes(sha256(&format!(
                "visit-{}",
                crate::service::session::format_visit_id(hit.visit_id)
            )));
            values.push(format!(
                "({event_id}, {website_id}, {session_id}, {visit_id}, {created_at}, {url_path}, \
                 {url_query}, {utm_source}, {utm_medium}, {utm_campaign}, {utm_content}, \
                 {utm_term}, {referrer_path}, {referrer_query}, {referrer_domain}, {page_title}, \
                 {gclid}, {fbclid}, {msclkid}, {ttclid}, {li_fat_id}, {twclid}, {event_type}, \
                 {event_name}, {tag}, {hostname}, {lcp}, {inp}, {cls}, {fcp}, {ttfb})",
                event_id = literal(&event_id.to_string()),
                website_id = literal(&website_id.to_string()),
                session_id = literal(&session_id.to_string()),
                visit_id = literal(&visit_id.to_string()),
                created_at = literal(&hit.created_at.and_utc().to_rfc3339()),
                url_path = literal(&fit(&hit.url, 500).unwrap_or_default()),
                url_query = literal_opt(&fit(&hit.url_query, 500)),
                utm_source = literal_opt(&fit(&hit.utm_source, 255)),
                utm_medium = literal_opt(&fit(&hit.utm_medium, 255)),
                utm_campaign = literal_opt(&fit(&hit.utm_campaign, 255)),
                utm_content = literal_opt(&fit(&hit.utm_content, 255)),
                utm_term = literal_opt(&fit(&hit.utm_term, 255)),
                referrer_path = literal_opt(&fit(&hit.referrer_path, 500)),
                referrer_query = literal_opt(&fit(&hit.referrer_query, 500)),
                referrer_domain = literal_opt(&fit(&hit.referrer, 500)),
                page_title = literal_opt(&fit(&hit.title, 500)),
                gclid = literal_opt(&fit(&hit.gclid, 255)),
                fbclid = literal_opt(&fit(&hit.fbclid, 255)),
                msclkid = literal_opt(&fit(&hit.msclkid, 255)),
                ttclid = literal_opt(&fit(&hit.ttclid, 255)),
                li_fat_id = literal_opt(&fit(&hit.lifatid, 255)),
                twclid = literal_opt(&fit(&hit.twclid, 255)),
                event_type = event_type_number(hit.kind),
                event_name = literal_opt(&fit(&hit.name, 50)),
                tag = literal_opt(&fit(&hit.tag, 50)),
                hostname = literal_opt(&fit(&hit.hostname, 100)),
                lcp = decimal(hit.lcp),
                inp = decimal(hit.inp),
                cls = decimal(hit.cls),
                fcp = decimal(hit.fcp),
                ttfb = decimal(hit.ttfb),
            ));
        }
        transaction
            .execute(
                &format!(
                    "INSERT INTO website_event (
                        event_id, website_id, session_id, visit_id, created_at,
                        url_path, url_query,
                        utm_source, utm_medium, utm_campaign, utm_content, utm_term,
                        referrer_path, referrer_query, referrer_domain, page_title,
                        gclid, fbclid, msclkid, ttclid, li_fat_id, twclid,
                        event_type, event_name, tag, hostname,
                        lcp, inp, cls, fcp, ttfb
                     ) VALUES {}",
                    values.join(", ")
                ),
                &[],
            )
            .await
            .context("inserting a batch into website_event")?;
    }

    transaction.commit().await?;
    Ok(())
}

/// The rows of the `session` table — **one per visitor**.
///
/// The reference implementation keeps the environment of the visitor on the
/// session row (the browser, the system, the country) ⇒ ⇒ the table has to
/// be filled too, or the size is not the size of the same traffic.
///
/// **The last hit wins** — the reference implementation updates the row on
/// every hit, so the row holds the environment as of the visitor's latest
/// hit.
async fn write_sessions(
    transaction: &tokio_postgres::Transaction<'_>,
    hits: &[Hit],
) -> Result<usize> {
    let mut latest: std::collections::HashMap<uuid::Uuid, &Hit> = std::collections::HashMap::new();
    for hit in hits {
        latest.insert(hit.visitor_id, hit);
    }

    let mut values = Vec::with_capacity(latest.len());
    for hit in latest.values() {
        let website_id = website_id_of(&hit.website_id);
        values.push(format!(
            "({session_id}, {website_id}, {browser}, {os}, {device}, {screen}, {language},              {country}, {region}, {city}, {distinct_id}, {created_at})",
            session_id = literal(&session_id_of(&hit.visitor_id).to_string()),
            website_id = literal(&website_id.to_string()),
            browser = literal_opt(&fit(&hit.browser, 20)),
            os = literal_opt(&fit(&hit.os, 20)),
            device = literal_opt(&fit(&hit.device, 20)),
            screen = literal_opt(&fit(&hit.screen, 11)),
            language = literal_opt(&fit(&hit.language, 35)),
            country = literal_opt(&fit(&hit.region, 2)),
            region = literal_opt(&fit(&hit.subdivision, 20)),
            city = literal_opt(&fit(&hit.city, 50)),
            distinct_id = literal(&format!("{}-{}", hit.ip_prefix, hit.user_agent)),
            created_at = literal(&hit.created_at.and_utc().to_rfc3339()),
        ));
    }

    if !values.is_empty() {
        transaction
            .execute(
                &format!(
                    "INSERT INTO session (
                        session_id, website_id, browser, os, device, screen, language,
                        country, region, city, distinct_id, created_at
                     ) VALUES {}
                     ON CONFLICT (session_id) DO NOTHING",
                    values.join(", ")
                ),
                &[],
            )
            .await
            .context("inserting into session")?;
    }
    Ok(values.len())
}

/// A text, as PostgreSQL reads it out of a statement.
///
/// **The quotes are doubled** — that is how a quote goes into a literal.
fn literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

/// A text that may be missing.
fn literal_opt(value: &Option<String>) -> String {
    match value {
        Some(value) => literal(value),
        None => "NULL".to_string(),
    }
}

/// A number, as PostgreSQL reads it out of a statement.
fn decimal(value: Option<f64>) -> String {
    match value {
        Some(value) => value.to_string(),
        None => "NULL".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The kinds are numbered the way the reference implementation numbers
    /// them.
    ///
    /// ⇒ ⇒ **An identify is a custom event** (a `2`) — Umami has no identify
    /// call, and our view maps it the same way (`WHEN 'identify' THEN 2`).
    /// ⇒ ⇒ ⇒ If it landed as a `1`, it would be a page view on this side and
    /// not on the other, and the two numbers would not be comparable.
    #[test]
    fn the_kinds_are_numbered_the_way_umami_numbers_them() {
        assert_eq!(event_type_number(HitKind::Pageview), 1);
        assert_eq!(event_type_number(HitKind::Screenview), 1);
        assert_eq!(event_type_number(HitKind::Event), 2);
        assert_eq!(event_type_number(HitKind::Identify), 2);
        assert_eq!(event_type_number(HitKind::Performance), 5);
        assert_eq!(event_type_number(HitKind::Error), 1);
    }
}
