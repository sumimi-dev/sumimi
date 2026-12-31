//! The cold tier: the days that are due become shards, and the reports do
//! not notice.
//!
//! **The rows move; the answers do not.** That is the whole promise of the
//! cold tier: the old rows leave the DuckDB file and become Parquet shards
//! beside it, and every report answers the same numbers as before.


use sumimi::service::pool::Db;
use sumimi::service::storage::{Dimension, ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// **The org the uptime's checks belong to** — the tests' own.
const ORG: &str = "test-org";

/// A temporary directory that cleans itself up.
struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let directory = std::env::temp_dir().join(format!(
            "sumimi-test-{name}-{}-{:?}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        Temp(directory)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Ten page views over three days — all of them old enough to be sealed.
fn old_hits(website_id: &str) -> Vec<sumimi::service::models::Hit> {
    let now = chrono::Utc::now().naive_utc();
    (0..10)
        .map(|index| {
            HitBuilder::new(
                website_id,
                &format!("session-{index}"),
                &format!("visitor-{}", index % 4),
            )
            .url(if index % 2 == 0 { "/a" } else { "/b" })
            .region("DE")
            .at(now - chrono::Duration::days(3 + index % 3))
            .build()
        })
        .collect()
}

#[test]
fn the_cold_tier_holds_the_old_rows() {
    let directory = Temp::new("cold-tier");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db
        .create_website("Example", None, 0, None,sumimi::service::db::NO_ORG)
        .unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    let query = ReportQuery::new(&site.id, TimeRange::last_days(7));
    let before = db.summary(&query).unwrap();
    let pages_before = db.breakdown(&query, Dimension::Url).unwrap();
    assert_eq!(before.pageviews, 10, "the ten hits should be there");

    // **The cold tier's turn** — no grace, so the days that are due go.
    let sealed = db.seal_cold(0).unwrap();
    assert!(sealed.rows > 0, "the old rows should have been sealed");
    assert!(
        !db.cold().has_shards(&site.id),
        "the shards are waiting — the reports do not see them yet"
    );

    // **The reports still say the same** — the waiting shards are invisible,
    // so the day is not counted twice.
    let waiting = db.summary(&query).unwrap();
    assert_eq!(
        waiting.pageviews, before.pageviews,
        "the day must not be counted twice while its shard waits"
    );

    // **The hot rows are still there** — they go only after the backup is
    // verified, and that is the job's business, not the seal's.
    let hot = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let count = conn.query_row(
                &format!(
                    "SELECT count(*) FROM {}.website_event",
                    sumimi::service::db::site_alias(&site.id)
                ),
                [],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .unwrap()
    };
    assert_eq!(hot(&db), 10, "the seal does not delete the hot rows");

    // **Now they go** — what the job does once the backup is verified: the
    // hot rows leave and the shards become visible, both in one lock.
    db.finish_cold(&sealed.shards).unwrap();
    assert_eq!(hot(&db), 0, "the hot rows should have gone into the shards");
    assert!(
        db.cold().has_shards(&site.id),
        "the shards are published now"
    );

    // **The numbers are the same** — the rows moved, the answers did not.
    let after = db.summary(&query).unwrap();
    assert_eq!(before.pageviews, after.pageviews);
    assert_eq!(before.visitors, after.visitors);
    assert_eq!(before.views, after.views);
    assert_eq!(before.bounces, after.bounces);

    let pages_after = db.breakdown(&query, Dimension::Url).unwrap();
    assert_eq!(pages_before.len(), pages_after.len());
    for (left, right) in pages_before.iter().zip(pages_after.iter()) {
        assert_eq!(left.value, right.value);
        assert_eq!(left.name, right.name);
    }
}

/// A restart must not hand out the ids the shards already hold.
///
/// **The rows that carry the ids leave the hot tier** when they are sealed ⇒ ⇒
/// the largest id in the tables falls ⇒ ⇒ so the counter is seeded from the
/// instance's own bookkeeping — the high-water mark in the main file's
/// `meta`.
#[test]
fn a_restart_does_not_hand_out_the_ids_the_shards_hold() {
    let directory = Temp::new("cold-ids");
    let path = directory.0.join("data.duckdb");

    let site_id = {
        let db = Db::open(&path, "128MB").unwrap();
        let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();
        db.write_batch(&old_hits(&site.id)).unwrap();
        let sealed = db.seal_cold(0).unwrap();
        db.finish_cold(&sealed.shards).unwrap();
        site.id
    };

    // **A restart** — the counter is seeded again, from the bookkeeping.
    let db = Db::open(&path, "128MB").unwrap();
    db.write_batch(&old_hits(&site_id)).unwrap();

    let alias = sumimi::service::db::site_alias(&site_id);
    let glob = db
        .cold()
        .site_dir(&site_id)
        .join("part=*")
        .join("*.parquet")
        .to_string_lossy()
        .replace('\'', "''");

    let (hot, cold): (u64, u64) = db
        .with_read(|conn| {
            let hot: Option<uuid::Uuid> = conn.query_row(
                &format!("SELECT MIN(event_id) FROM {alias}.website_event"),
                [],
                |row| row.get(0),
            )?;
            let cold: Option<uuid::Uuid> = conn.query_row(
                &format!("SELECT MAX(event_id) FROM read_parquet('{glob}')"),
                [],
                |row| row.get(0),
            )?;
            Ok((
                hot.map(|id| sumimi::service::event_id::counter_of(&id)).unwrap_or(0),
                cold.map(|id| sumimi::service::event_id::counter_of(&id)).unwrap_or(0),
            ))
        })
        .unwrap();

    assert!(cold > 0, "the shards should hold the old ids");
    assert!(
        hot > cold,
        "the ids of a new run must be above the ones the shards hold ({hot} vs {cold})"
    );
}

/// The shards of one table must not be read as another table's.
///
/// **A day holds three tables** — the events, their properties, the revenue —
/// and their shards live in the same directory ⇒ ⇒ the read has to name the
/// table it wants, or the schemas mix and the numbers are wrong.
#[test]
fn the_cold_read_names_its_table() {
    let directory = Temp::new("cold-tables");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();

    let now = chrono::Utc::now().naive_utc();
    let hits: Vec<sumimi::service::models::Hit> = (0..10)
        .map(|index| {
            HitBuilder::new(&site.id, &format!("s{index}"), &format!("v{index}"))
                .url("/a")
                .region("DE")
                .at(now - chrono::Duration::days(3))
                .properties([sumimi::service::models::Property {
                    key: "plan".to_string(),
                    value: sumimi::service::models::PropertyValue::Text("pro".to_string()),
                }])
                .build()
        })
        .collect();
    db.write_batch(&hits).unwrap();

    // **The properties have their own shards** — the same directory.
    let sealed = db.seal_cold(0).unwrap();
    // **The hot rows go** — what the job does once the shard is verified.
    db.finish_cold(&sealed.shards).unwrap();

    let query = ReportQuery::new(&site.id, TimeRange::last_days(7));
    let log = db.event_log(&query).unwrap();
    assert_eq!(log.len(), 10, "the ten events should be there");
    let with_data = log.iter().filter(|row| row.data.is_some()).count();
    assert_eq!(
        with_data, 10,
        "the properties of every event should come back from the cold tier"
    );
}

/// A day whose upload failed must be uploaded again — not written again.
///
/// **The shard waits** until the bucket has it ⇒ ⇒ if the upload fails, the
/// shard stays in the waiting room ⇒ ⇒ the next round must pick it up
/// (and must not write it a second time).
#[test]
fn an_unfinished_day_is_picked_up_again() {
    let directory = Temp::new("cold-resume");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The first round** — the shards are written and they wait.
    let first = db.seal_cold(0).unwrap();
    assert!(first.rows > 0, "the old rows should have been sealed");
    assert!(
        !db.cold().has_shards(&site.id),
        "nothing is published until the bucket has it"
    );

    // **The second round** — the same days come up again.
    let second = db.seal_cold(0).unwrap();
    assert_eq!(
        second.rows, first.rows,
        "the waiting shards are picked up again — not written again"
    );
    assert_eq!(second.shards.len(), first.shards.len());
    for (left, right) in first.shards.iter().zip(second.shards.iter()) {
        assert_eq!(left.path, right.path, "it is the same file");
    }

    // **Now it is published.**
    db.finish_cold(&second.shards).unwrap();
    assert!(db.cold().has_shards(&site.id), "the shards are published");
}

/// The shards must be **Iceberg data files** — every column carries the field
/// id the readers map the columns by.
///
/// **Without the ids the file is not "unreadable", it is read as empty** (the
/// DuckDB Iceberg extension returns the rows with every column null, silently)
/// ⇒ ⇒ so this is asserted, not assumed.
#[test]
fn the_shards_carry_the_field_ids() {
    let directory = Temp::new("cold-field-ids");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The shards** — every file under the parts.
    let mut files = Vec::new();
    for entry in std::fs::read_dir(db.cold().site_dir(&site.id)).unwrap() {
        let part = entry.unwrap().path();
        if !part.is_dir() {
            continue;
        }
        for shard in std::fs::read_dir(&part).unwrap() {
            let path = shard.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("parquet") {
                files.push(format!("'{}'", path.to_string_lossy().replace('\'', "''")));
            }
        }
    }
    assert!(!files.is_empty(), "there should be shards to look at");
    let list = format!("[{}]", files.join(", "));

    let (with_ids, columns, nested): (i64, i64, i64) = db
        .with_read(|conn| {
            let with_ids: i64 = conn.query_row(
                &format!(
                    "SELECT count(*) FROM parquet_schema({list}) WHERE field_id IS NOT NULL"
                ),
                [],
                |row| row.get(0),
            )?;
            let columns: i64 = conn.query_row(
                &format!(
                    "SELECT count(*) FROM parquet_schema({list}) WHERE name <> 'duckdb_schema'"
                ),
                [],
                |row| row.get(0),
            )?;
            // **The nested fields of a map** — the ones DuckDB cannot give an
            // id to (its `FIELD_IDS` is a flat map of column names, so a
            // dotted name is refused; measured in
            // `service/examples/props_fieldids.rs`).
            let nested: i64 = conn.query_row(
                &format!(
                    "SELECT count(*) FROM parquet_schema({list}) \
                     WHERE field_id IS NULL AND name IN ('key', 'value', 'key_value')"
                ),
                [],
                |row| row.get(0),
            )?;
            Ok((with_ids, columns, nested))
        })
        .unwrap();
    assert!(
        columns > 0,
        "the shards should have columns ({columns} columns, {with_ids} with an id)"
    );
    // **Every column of the table carries its id** — and the only ones
    // without are the fields **inside** a map, which DuckDB's writer cannot
    // give an id to (the schema declares them; the readers map the nested
    // fields by their names).
    assert_eq!(
        with_ids + nested,
        columns,
        "every column of every shard must carry its field id — the map's nested \
         fields are the exception, and only that"
    );
    assert!(
        nested > 0,
        "the shards should have map columns (their nested fields have no id)"
    );
}

/// **The visits sit in one piece** —— the shard's key groups them.
///
/// **The traffic is interleaved on purpose**: the rows of two visits arrive
/// alternating ⇒ ⇒ the arrival order scatters them ⇒ ⇒ only the key can
/// bring them together ⇒ ⇒ this is the promise of [D-079]'s shape
/// (the day, then the visit, then the event).
#[test]
fn the_shards_group_the_visits() {
    let directory = Temp::new("cold-group");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None,sumimi::service::db::NO_ORG).unwrap();

    let now = chrono::Utc::now().naive_utc();
    let day = now - chrono::Duration::days(3);
    let mut hits = Vec::new();
    for index in 0..4i64 {
        // **Two visits, alternating** —— four rows each, one after the other.
        for (name, counter) in [("a", 1u64), ("b", 2)] {
            hits.push(
                HitBuilder::new(
                    &site.id,
                    &format!("session-{name}"),
                    &format!("visitor-{name}"),
                )
                .visit_id(sumimi::service::event_id::compose_version(
                    sumimi::service::event_id::VISIT_VERSION,
                    1,
                    counter,
                ))
                .url("/a")
                .region("DE")
                .at(day + chrono::Duration::seconds(index * 2 + counter as i64 - 1))
                .build(),
            );
        }
    }
    db.write_batch(&hits).unwrap();

    // **The day is due** —— it is sealed and the hot rows go.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The shards** — the rows in the order the files hold them.
    let mut files = Vec::new();
    for entry in std::fs::read_dir(db.cold().site_dir(&site.id)).unwrap() {
        let part = entry.unwrap().path();
        if !part.is_dir() {
            continue;
        }
        for shard in std::fs::read_dir(&part).unwrap() {
            let path = shard.unwrap().path();
            if path.extension().and_then(|e| e.to_str()) == Some("parquet") {
                files.push(format!("'{}'", path.to_string_lossy().replace('\'', "''")));
            }
        }
    }
    assert!(!files.is_empty(), "there should be shards to look at");
    let list = format!("[{}]", files.join(", "));

    let visits: Vec<String> = db
        .with_read(|conn| {
            let mut stmt =
                conn.prepare(&format!("SELECT visit_id::VARCHAR FROM read_parquet({list})"))?;
            let mut rows = stmt.query([])?;
            let mut out = Vec::new();
            while let Some(row) = rows.next()? {
                out.push(row.get(0)?);
            }
            Ok(out)
        })
        .unwrap();

    assert_eq!(visits.len(), 8, "the shard should hold the eight rows");
    // **How many pieces the file holds** — one per change of visit.
    let mut pieces = 0;
    let mut current = "";
    for visit in &visits {
        if visit != current {
            pieces += 1;
            current = visit;
        }
    }
    assert_eq!(
        pieces, 2,
        "the two visits should sit in one piece each — the file holds {visits:?}"
    );
}

/// **The retention window reaches the cold tier.**
///
/// **The window is about the disk, not about the file** ⇒ ⇒ a day that is out
/// of the window is out of the disk, wherever it is written ⇒ ⇒ the shards go
/// with the hot rows.
#[test]
fn the_retention_window_takes_the_shards_too() {
    let directory = Temp::new("cold-prune");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    // **A site that keeps one day of history.**
    let site = db.create_website("Example", None, 1, None,sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The days are sealed and published** —— the rows are in the shards now.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert!(db.cold().has_shards(&site.id), "the shards should be there");

    let query = ReportQuery::new(&site.id, TimeRange::last_days(7));
    let before = db.summary(&query).unwrap();
    assert_eq!(before.pageviews, 10, "the ten hits should be there");

    // **The prune** —— the window is one day, the hits are three days old.
    db.prune(None, 0).unwrap();

    // **The shards are gone** —— the disk is the window, not just the file.
    assert!(
        !db.cold().has_shards(&site.id),
        "the shards should have gone with the window"
    );
    let after = db.summary(&query).unwrap();
    assert_eq!(
        after.pageviews, 0,
        "the rows that are out of the window are not counted any more"
    );
}

/// **The uptime has a cold tier of its own.**
///
/// **The checks are not a website's rows** ⇒ ⇒ they live in the main file ⇒ ⇒
/// their shards live in a tree of their own ⇒ ⇒ but the way they leave the
/// hot tier is the web's way: a day becomes a shard, the shard is read back,
/// and only then do the hot rows go ⇒ ⇒ ⇒.
#[test]
fn the_uptime_has_a_cold_tier_of_its_own() {
    let directory = Temp::new("cold-uptime");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **The checks of two targets over three days** —— old enough to be
    // sealed (the seal leaves the last day alone).
    let now = chrono::Utc::now().naive_utc();
    let checks: Vec<sumimi::service::uptime::UptimeCheck> = (0..24)
        .map(|index| sumimi::service::uptime::UptimeCheck {
            status: if index % 5 != 0 {
                sumimi::service::uptime::STATUS_UP
            } else {
                sumimi::service::uptime::STATUS_DOWN
            },
            http_code: Some(200),
            latency_ms: Some(100 + index as u64),
            error: None,
            network_ok: None,
            ..sumimi::service::uptime::UptimeCheck::new(
                if index % 2 == 0 { "target-a" } else { "target-b" },
                Some("https://example.com/health".to_string()),
                now - chrono::Duration::days(2 + index % 3) + chrono::Duration::minutes(index),
                ORG,
            )
        })
        .collect();
    db.write_uptime_checks(&checks).unwrap();

    let since = (now - chrono::Duration::days(7)).and_utc().timestamp();
    let before = db.uptime_checks(ORG, "target-a", since, 100).unwrap();
    assert_eq!(before.len(), 12, "the twelve checks of the target should be there");

    // **The cold tier's turn** —— the uptime's days are sealed with the web's.
    let sealed = db.seal_cold(0).unwrap();
    assert!(
        sealed.rows > 0,
        "the uptime's checks should have been sealed"
    );
    assert!(
        sealed
            .days
            .iter()
            .any(|(site, _)| {
                site.ends_with(&format!(
                    "{}/{}",
                    sumimi::service::cold::UPTIME_SITE,
                    sumimi::service::cold::UPTIME_VERSION
                ))
            }),
        "the uptime's days should be in the list"
    );

    // **The hot rows are still there** —— they go only after the backup.
    let hot: i64 = db
        .with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            let count: i64 = conn.query_row(
                &format!("SELECT count(*) FROM {alias}.uptime_check"),
                [],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .unwrap();
    assert_eq!(hot, 24, "the seal does not delete the hot rows");

    // **Now they go** —— what the job does once the backup is verified.
    db.finish_cold(&sealed.shards).unwrap();
    let hot: i64 = db
        .with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            let count: i64 = conn.query_row(
                &format!("SELECT count(*) FROM {alias}.uptime_check"),
                [],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .unwrap();
    assert_eq!(hot, 0, "the hot rows should have gone into the shards");

    // **The panel reads the same rows** —— the cold tier and the hot tier are
    // one table.
    let after = db.uptime_checks(ORG, "target-a", since, 100).unwrap();
    assert_eq!(
        after.len(),
        before.len(),
        "the rows moved, the answers did not"
    );
    assert_eq!(
        after[0].at, before[0].at,
        "the newest check is the same one"
    );
    assert_eq!(after[0].latency_ms, before[0].latency_ms);
}

/// **The uptime's rows have a retention window too.**
///
/// **The window is about the disk** ⇒ ⇒ the checks that are out of it go from
/// the hot tier and from the shards ⇒ ⇒ ⇒.
#[test]
fn the_uptime_rows_have_a_retention_window() {
    let directory = Temp::new("cold-uptime-prune");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let checks: Vec<sumimi::service::uptime::UptimeCheck> = (0..12)
        .map(|index| sumimi::service::uptime::UptimeCheck {
            status: sumimi::service::uptime::STATUS_UP,
            http_code: Some(200),
            latency_ms: Some(120),
            error: None,
            network_ok: None,
            ..sumimi::service::uptime::UptimeCheck::new(
                "target-a",
                None,
                now - chrono::Duration::days(3 + index % 3),
                ORG,
            )
        })
        .collect();
    db.write_uptime_checks(&checks).unwrap();

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert!(
        db.cold().has_shards(&db.cold().uptime_key(ORG)),
        "the shards should be there"
    );

    // **The prune** —— the window is one day, the checks are three days old.
    db.prune(None, 1).unwrap();

    let hot: i64 = db
        .with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            let count: i64 = conn.query_row(
                &format!("SELECT count(*) FROM {alias}.uptime_check"),
                [],
                |row| row.get(0),
            )?;
            Ok(count)
        })
        .unwrap();
    assert_eq!(hot, 0, "the checks that are out of the window are gone");

    let since = (now - chrono::Duration::days(7)).and_utc().timestamp();
    let after = db.uptime_checks(ORG, "target-a", since, 100).unwrap();
    assert!(
        after.is_empty(),
        "the checks that are out of the window are not counted any more"
    );
}

/// **The uptime's shards are folded into parts, like the web's.**
///
/// **The merge is the same flow** ⇒ ⇒ the days of a part become one shard ⇒ ⇒
/// and the panel does not notice ⇒ ⇒ ⇒.
///
/// **The format is the uptime's own** ⇒ ⇒ v2 (the delta encodings — the
/// moment's neighbours are the checker's interval) ⇒ ⇒ while the web's
/// shards stay v1 ⇒ ⇒ ⇒.
#[test]
fn the_uptime_parts_are_folded_and_keep_their_format() {
    let directory = Temp::new("cold-uptime-merge");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **Ten days of checks** —— enough for a whole part to be complete.
    //
    // **Ten days, not forty hours** — the part is folded only when it holds
    // more than one shard, and forty hours of checks land in two parts with
    // one shard each, so the fold never happened and the test passed or
    // failed depending on the hour of the day it ran at. **The checks are
    // six hours apart**, and a part is a week on a Monday grid, so some part
    // holds more than one day whatever day of the week this runs on.
    let now = chrono::Utc::now().naive_utc();
    let checks: Vec<sumimi::service::uptime::UptimeCheck> = (0..240)
        .map(|index| sumimi::service::uptime::UptimeCheck {
            status: sumimi::service::uptime::STATUS_UP,
            http_code: Some(200),
            latency_ms: Some(120),
            error: None,
            network_ok: None,
            ..sumimi::service::uptime::UptimeCheck::new(
                "target-a",
                None,
                now - chrono::Duration::days(10) + chrono::Duration::hours(index * 6),
                ORG,
            )
        })
        .collect();
    db.write_uptime_checks(&checks).unwrap();

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The shards are v2** —— the format the uptime's own rows earn.
    let version = db
        .with_read(|conn| {
            let glob = db
                .cold()
                .site_dir(&db.cold().uptime_key(ORG))
                .join("part=*")
                .join("uptime_check.sumimi.*.parquet")
                .to_string_lossy()
                .replace('\'', "''");
            let version: i64 = conn.query_row(
                &format!("SELECT DISTINCT format_version FROM parquet_file_metadata('{glob}')"),
                [],
                |row| row.get(0),
            )?;
            Ok(version)
        })
        .unwrap();
    assert_eq!(version, 2, "the uptime's shards are parquet v2");

    // **The part is folded** —— one shard holds the week's checks.
    let merged = db.merge_cold(0).unwrap();
    assert!(!merged.is_empty(), "a part should have been folded");

    // **The panel reads the same rows** —— the fold did not change anything.
    let since = (now - chrono::Duration::days(30)).and_utc().timestamp();
    let after = db.uptime_checks(ORG, "target-a", since, 1_000).unwrap();
    assert_eq!(after.len(), 240, "the checks should still be there");
}

// --------------------------------------------------------------------------------------
// The telemetry
// --------------------------------------------------------------------------------------

/// **The telemetry the tests write** — a resource, a record, a point and a
/// span, all of them at the given moment.
///
/// ⇒ ⇒ **The moments are nanoseconds** ⇒ ⇒ — OpenTelemetry's own unit ⇒ ⇒ —
/// and the tests' are two days apart, so one of them is sealed and the other
/// is not ⇒ ⇒ ⇒.
fn telemetry(at: i64) -> (
    Vec<sumimi::service::otel::OtelResource>,
    Vec<sumimi::service::otel::OtelLog>,
    Vec<sumimi::service::otel::OtelMetric>,
    Vec<sumimi::service::otel::OtelSpan>,
) {
    let resource = sumimi::service::otel::OtelResource {
        resource_id: "res-1".to_string(),
        kind: "service".to_string(),
        ..Default::default()
    };
    let log = sumimi::service::otel::OtelLog {
        resource_id: "res-1".to_string(),
        scope_name: Some("sumimi".to_string()),
        timestamp: at,
        observed_timestamp: Some(at),
        severity_number: Some(9),
        severity_text: Some("INFO".to_string()),
        body: Some("the order went through".to_string()),
        trace_id: Some("5b8efff798038103d269b633813fc60c".to_string()),
        ..Default::default()
    };
    let metric = sumimi::service::otel::OtelMetric {
        resource_id: "res-1".to_string(),
        scope_name: Some("sumimi".to_string()),
        name: "http.server.duration".to_string(),
        kind: "gauge".to_string(),
        timestamp: at,
        value: Some(12.5),
        unit: Some("ms".to_string()),
        ..Default::default()
    };
    let span = sumimi::service::otel::OtelSpan {
        resource_id: "res-1".to_string(),
        scope_name: Some("sumimi".to_string()),
        trace_id: "5b8efff798038103d269b633813fc60c".to_string(),
        span_id: "eee19b7ec3c1b174".to_string(),
        name: "POST /checkout".to_string(),
        kind: "server".to_string(),
        start_timestamp: at,
        end_timestamp: Some(at + 50_000_000),
        status_code: Some(1),
        ..Default::default()
    };
    (
        vec![resource],
        vec![log],
        vec![metric],
        vec![span],
    )
}

/// **The telemetry has a cold tier of its own.**
///
/// **The telemetry is the org's data** ⇒ ⇒ — not a website's ⇒ ⇒ — so its
/// rows leave the hot file into the org's own tree ⇒ ⇒ ⇒, and the way they
/// leave it is the web's way: a day becomes a shard, the shard is read back,
/// and only then do the hot rows go ⇒ ⇒ ⇒.
#[test]
fn the_telemetry_has_a_cold_tier_of_its_own() {
    let directory = Temp::new("otel-cold");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **Two days apart** ⇒ ⇒ — the older one is sealed, the newer one is not
    // ⇒ ⇒ ⇒ (the seal leaves the last day alone).
    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;

    for at in [old, fresh] {
        let (resources, logs, metrics, spans) = telemetry(at);
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    }

    // **The window holds both** ⇒ ⇒ — the old one and the fresh one ⇒ ⇒ ⇒.
    let query = sumimi::service::otel::OtelQuery::new(ORG, old - 1, fresh + 1, 60_000_000_000);
    let before = db.otel_log_page(&query).unwrap();
    assert_eq!(before.len(), 2, "both records should be there");

    // **The cold tier's turn** — no grace, so the days that are due go.
    let sealed = db.seal_cold(0).unwrap();
    assert!(
        sealed.rows > 0,
        "the old telemetry should have been sealed ({:?})",
        sealed.days
    );
    assert!(
        sealed
            .days
            .iter()
            .any(|(tree, _)| tree.ends_with(&format!(
                "{}/{}",
                sumimi::service::cold::OTEL_SITE,
                sumimi::service::cold::OTEL_VERSION
            ))),
        "the telemetry's days should be in the list"
    );

    // **The reports still say the same** — the waiting shards are invisible,
    // so the day is not counted twice.
    let waiting = db.otel_log_page(&query).unwrap();
    assert_eq!(
        waiting.len(),
        before.len(),
        "the day must not be counted twice while its shard waits"
    );

    // **Now they go** — what the job does once the backup is verified.
    db.finish_cold(&sealed.shards).unwrap();

    // **The shards are published** ⇒ ⇒ — in the org's own tree ⇒ ⇒ ⇒.
    assert!(
        db.cold().has_shards(&db.cold().otel_key(ORG)),
        "the shards should be published"
    );

    // **The numbers are the same** — the rows moved, the answers did not.
    let after = db.otel_log_page(&query).unwrap();
    assert_eq!(after.len(), before.len(), "no row is lost and none is twice");
    let bodies: Vec<&str> = after.iter().filter_map(|row| row.body.as_deref()).collect();
    assert_eq!(
        bodies,
        vec!["the order went through", "the order went through"],
        "both records are there"
    );

    // **The extent is the same** ⇒ ⇒ — it is asked over the whole history ⇒
    // ⇒ — and the cold rows are part of it ⇒ ⇒ ⇒.
    let extent = db.otel_extent(&query).unwrap();
    assert_eq!(
        extent,
        Some((old, fresh)),
        "the first and the last moment do not move"
    );

    // **The metric and the span are there too** ⇒ ⇒ — the three tables are
    // one tree ⇒ ⇒ ⇒.
    let metrics = db.otel_metrics(ORG, None, 10).unwrap();
    assert_eq!(metrics.len(), 2, "both points should be there");
    let spans = db.otel_span_page(&query).unwrap();
    assert_eq!(spans.len(), 2, "both spans should be there");
}

/// **The hot rows of the telemetry go, and the shards hold them.**
///
/// **The rows leave the hot file** ⇒ ⇒ — that is the point of the cold tier
/// ⇒ ⇒ — and the shards hold exactly what the hot rows held ⇒ ⇒ ⇒.
#[test]
fn the_telemetry_leaves_the_hot_file() {
    let directory = Temp::new("otel-cold-hot");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs, metrics, spans) = telemetry(old);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    // **A newer row** — the producer moved on, so the old day is closed.
    let newer = (now - chrono::Duration::days(2)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs, metrics, spans) = telemetry(newer);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();

    let hot = |db: &Db| -> (i64, i64, i64) {
        db.with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            let mut counts = (0, 0, 0);
            for (index, table) in ["otel_log", "otel_metric", "otel_span"].iter().enumerate() {
                let count: i64 = conn.query_row(
                    &format!("SELECT count(*) FROM {alias}.{table}"),
                    [],
                    |row| row.get(0),
                )?;
                match index {
                    0 => counts.0 = count,
                    1 => counts.1 = count,
                    _ => counts.2 = count,
                }
            }
            Ok(counts)
        })
        .unwrap()
    };
    assert_eq!(hot(&db), (2, 2, 2), "the rows are in the hot file");

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    assert_eq!(
        hot(&db),
        (0, 0, 0),
        "every row that is due left the hot file"
    );
    assert!(
        db.cold().has_shards(&db.cold().otel_key(ORG)),
        "the shards should be there"
    );
    // **The shards hold the rows** ⇒ ⇒ — the same count, read back from the
    // Parquet files ⇒ ⇒ ⇒.
    let shard_rows: i64 = db
        .with_read(|conn| {
            let glob = db
                .cold()
                .otel_dir(ORG)
                .join("part=*")
                .join("otel_log.sumimi.*.parquet")
                .to_string_lossy()
                .replace('\'', "''");
            // **No shards is zero** — the glob matches nothing.
            let count: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM read_parquet('{glob}')"),
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            Ok(count)
        })
        .unwrap();
    assert_eq!(shard_rows, 2, "the shards hold both records");
}

/// **The telemetry's rows have a retention window too.**
///
/// **The window is about the disk** ⇒ ⇒ — the rows that are out of it go
/// from the hot tier and from the shards ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The window is the instance's** ⇒ ⇒ — the telemetry is the org's
/// data, not a website's ⇒ ⇒ — and it is the same knob the uptime's checks
/// follow ⇒ ⇒ ⇒.
#[test]
fn the_telemetry_rows_have_a_retention_window() {
    let directory = Temp::new("otel-cold-prune");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs, metrics, spans) = telemetry(old);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    // **A newer row** — the producer moved on, so the old day is closed.
    let newer = (now - chrono::Duration::days(2)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs, metrics, spans) = telemetry(newer);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert!(
        db.cold().has_shards(&db.cold().otel_key(ORG)),
        "the shards should be there"
    );

    // **The prune** — the window is one day, the records are three days old.
    db.prune(None, 1).unwrap();

    // **The shards are gone** — the disk is the window, not just the file.
    assert!(
        !db.cold().has_shards(&db.cold().otel_key(ORG)),
        "the shards should have gone with the window"
    );

    // **And the rows are not counted any more** ⇒ ⇒ — the window covers the
    // hot tier and the cold one ⇒ ⇒ ⇒.
    let query = sumimi::service::otel::OtelQuery::new(ORG, old - 1, old + 1, 60_000_000_000);
    let after = db.otel_log_page(&query).unwrap();
    assert!(
        after.is_empty(),
        "the records that are out of the window are not counted any more"
    );
}

/// **The telemetry's parts are folded, like the web's.**
///
/// **The merge is the same flow** ⇒ ⇒ — the days of a part become one shard
/// ⇒ ⇒ — and the report does not notice ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The format is the telemetry's own** ⇒ ⇒ — v1, the web's format ⇒ ⇒
/// — and the key is the moment and the resource ⇒ ⇒ ⇒.
#[test]
fn the_telemetry_parts_are_folded() {
    let directory = Temp::new("otel-cold-merge");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **Ten days of records** — enough for a whole part to be complete.
    let now = chrono::Utc::now().naive_utc();
    let first = (now - chrono::Duration::days(10)).and_utc().timestamp() * 1_000_000_000;
    for day in 0..10 {
        let at = first + day * 86_400_000_000_000;
        let (resources, logs, metrics, spans) = telemetry(at);
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    }

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The part is folded** — one shard holds the week's records.
    let merged = db.merge_cold(0).unwrap();
    assert!(!merged.is_empty(), "a part should have been folded");

    // **The records are still there** — the fold did not change anything.
    let query = sumimi::service::otel::OtelQuery::new(
        ORG,
        first - 1,
        first + 10 * 86_400_000_000_000,
        60_000_000_000,
    );
    let after = db.otel_log_page(&query).unwrap();
    assert_eq!(after.len(), 10, "the ten records should still be there");
}

/// **A row that arrives late is not lost** — the drill's lesson.
///
/// A producer that sends moments from the past — a backfill, a dataset from
/// another day — keeps filling a day that the seal has already taken. The
/// shard holds the rows that had come when it was written, so the rows that
/// come after it are not in it, and they must not be deleted either.
///
/// ⇒ ⇒ **The day that is due is archived** ⇒ ⇒ — and the row that arrives
/// after it goes into a shard of its own ⇒ ⇒ (the older shard is never
/// overwritten) ⇒ ⇒ ⇒.
#[test]
fn a_row_that_arrives_late_is_not_lost() {
    let directory = Temp::new("otel-cold-late");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    // **The day the producer is filling** — three days ago.
    let day = (now - chrono::Duration::days(3)).date().and_hms_opt(3, 0, 0).unwrap();
    let at = day.and_utc().timestamp() * 1_000_000_000;

    let hot = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.otel_log"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap()
    };
    let shards = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let glob = db
                .cold()
                .otel_dir(ORG)
                .join("part=*")
                .join("otel_log.sumimi.*.parquet")
                .to_string_lossy()
                .replace('\'', "''");
            // **No shards is zero** — the glob matches nothing.
            let count: i64 = conn
                .query_row(
                    &format!("SELECT count(*) FROM read_parquet('{glob}')"),
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            Ok(count)
        })
        .unwrap()
    };

    // **The first batch** — one row of that day.
    let (resources, logs, metrics, spans) = telemetry(at);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();

    // **The seal** — the day is older than the grace, so it is sealed.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert_eq!(
        hot(&db),
        0,
        "the row left the hot file — it is in a shard now"
    );
    assert_eq!(shards(&db), 1, "and the shard holds it");

    // **The producer sends that day again** — the late row.
    let (resources, logs, metrics, spans) = telemetry(at + 1_000_000);
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    assert_eq!(
        hot(&db),
        1,
        "the late row stays in the hot file — it is not in a shard yet"
    );
    assert_eq!(shards(&db), 1, "and the first shard still holds the first row");

    // **And the seal runs again** — the late row goes into a shard of its
    // own, and the older one is not overwritten.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert_eq!(
        hot(&db) + shards(&db),
        2,
        "every row sent is somewhere: the hot file or a shard"
    );
    assert_eq!(hot(&db), 0, "and the hot file is empty");
    assert_eq!(shards(&db), 2, "the two rows are in two shards");
}

/// **A row that no shard holds stays in the hot file.**
///
/// **The delete is driven by the shard** ⇒ ⇒ — so it names the rows the
/// shard holds ⇒ ⇒ and a row that only shares its moment and its resource
/// with an archived row is not one of them ⇒ ⇒ ⇒.
///
/// **The row arrives between the seal and the delete** ⇒ ⇒ — that is when
/// it can happen ⇒ ⇒ (the shard was written before it came) ⇒ ⇒ ⇒.
#[test]
fn a_row_that_is_not_in_the_shard_stays_hot() {
    let directory = Temp::new("otel-cold-exact");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;

    // **One row of the old day** ⇒ ⇒ — and one of the fresh day ⇒ ⇒ (the
    // clock moves past the old one ⇒ ⇒ ⇒).
    for at in [old, fresh] {
        let (resources, logs, metrics, spans) = telemetry(at);
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    }

    // **The seal takes the old day** ⇒ ⇒ — its shard holds one row ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    assert!(sealed.rows > 0, "the old day should have been sealed");

    // **The producer sends that day again** ⇒ ⇒ — the row arrives after the
    // shard was written ⇒ ⇒ and it is not the same row ⇒ ⇒ (another body)
    // ⇒ ⇒ ⇒.
    let (resources, mut logs, metrics, spans) = telemetry(old);
    logs[0].body = Some("another order went through".to_string());
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();

    // **Now the hot rows go** ⇒ ⇒ — what the job does once the backup is
    // verified ⇒ ⇒ ⇒.
    db.finish_cold(&sealed.shards).unwrap();

    // **The row that the shard does not hold is still there** ⇒ ⇒ — the
    // delete took the rows the shard holds and nothing else ⇒ ⇒ ⇒.
    let late = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let alias = sumimi::service::db::org_alias(ORG);
            conn.query_row(
                &format!(
                    "SELECT count(*) FROM {alias}.otel_log \
                     WHERE body = 'another order went through'"
                ),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap()
    };
    assert_eq!(
        late(&db),
        1,
        "the row that no shard holds must stay in the hot file"
    );

    // **And both records are there** ⇒ ⇒ — the archived one and the late one
    // ⇒ ⇒ ⇒.
    let query = sumimi::service::otel::OtelQuery::new(ORG, old - 1, fresh + 1, 60_000_000_000);
    let rows = db.otel_log_page(&query).unwrap();
    assert_eq!(rows.len(), 3, "no row is lost and none is twice");
}

/// **The rows of a day that was already archived go into a shard of their
/// own.**
///
/// **A shard is never overwritten** ⇒ ⇒ — so the rows that arrive after it
/// was written have a place of their own ⇒ ⇒ ⇒.
#[test]
fn the_late_rows_go_into_a_shard_of_their_own() {
    let directory = Temp::new("otel-cold-append");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;

    for at in [old, fresh] {
        let (resources, logs, metrics, spans) = telemetry(at);
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    }

    // **The first round** ⇒ ⇒ — the old day goes into its shard ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The producer sends that day again** ⇒ ⇒ ⇒.
    let (resources, mut logs, metrics, spans) = telemetry(old);
    logs[0].body = Some("another order went through".to_string());
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();

    // **And the seal runs again** ⇒ ⇒ — the late row goes into a shard of
    // its own ⇒ ⇒ (the older one is not overwritten) ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **Both records are there** ⇒ ⇒ ⇒.
    let query = sumimi::service::otel::OtelQuery::new(ORG, old - 1, fresh + 1, 60_000_000_000);
    let rows = db.otel_log_page(&query).unwrap();
    assert_eq!(rows.len(), 3, "no row is lost and none is twice");
}

/// **The fold does not eat its own result.**
///
/// **A part is folded into one file** ⇒ ⇒ — and a part that is folded twice
/// (a day that was filled again in between) must not lose its rows to its
/// own result ⇒ ⇒ ⇒.
#[test]
fn the_fold_does_not_eat_its_own_result() {
    let directory = Temp::new("otel-cold-fold");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **Two days of one week** ⇒ ⇒ — a Monday and a Tuesday of the week
    // before last ⇒ ⇒ (they share a part ⇒ ⇒ ⇒).
    let now = chrono::Utc::now().naive_utc();
    let monday = (now - chrono::Duration::days(14)).date();
    let monday = monday - chrono::Duration::days(chrono::Datelike::weekday(&monday).num_days_from_monday() as i64);
    let first = monday.and_hms_opt(3, 0, 0).unwrap().and_utc().timestamp() * 1_000_000_000;
    let second =
        (monday + chrono::Duration::days(1)).and_hms_opt(3, 0, 0).unwrap().and_utc().timestamp()
            * 1_000_000_000;
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;

    for at in [first, second, fresh] {
        let (resources, logs, metrics, spans) = telemetry(at);
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    }

    // **The seal takes the two days** ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The fold** ⇒ ⇒ — the week's shards become one file ⇒ ⇒ ⇒.
    db.merge_cold(0).unwrap();

    // **The producer sends the first day again** ⇒ ⇒ — so the part has a
    // shard to fold in once more ⇒ ⇒ ⇒.
    let (resources, mut logs, metrics, spans) = telemetry(first);
    logs[0].body = Some("another order went through".to_string());
    db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **And the fold runs again** ⇒ ⇒ — the part is folded once more ⇒ ⇒
    // ⇒.
    db.merge_cold(0).unwrap();

    // **Every row is still there** ⇒ ⇒ — the fold did not eat the result it
    // had written before ⇒ ⇒ ⇒.
    let query =
        sumimi::service::otel::OtelQuery::new(ORG, first - 1, fresh + 1, 60_000_000_000);
    let rows = db.otel_log_page(&query).unwrap();
    assert_eq!(rows.len(), 4, "no row is lost and none is twice");
}

/// **A web row that no shard holds stays in the hot file.**
///
/// ⇒ ⇒ **The web's cold tier deletes by the rows the shard holds** ⇒ ⇒ —
/// the event id and the revenue's own ⇒ ⇒ ⇒ — **and not by the day** ⇒ ⇒
/// (a row that arrived after the shard was written is not one of them) ⇒ ⇒
/// ⇒.
#[test]
fn a_web_row_that_is_not_in_the_shard_stays_hot() {
    let directory = Temp::new("cold-web-exact");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The seal takes the old days.**
    let sealed = db.seal_cold(0).unwrap();
    assert!(sealed.rows > 0, "the old rows should have been sealed");

    // **A row of one of those days arrives** — it is not in the shard.
    let now = chrono::Utc::now().naive_utc();
    let late = HitBuilder::new(&site.id, "session-late", "visitor-late")
        .url("/late")
        .at(now - chrono::Duration::days(3))
        .build();
    db.write_batch(&[late]).unwrap();

    // **Now the hot rows go** — the rows the shard holds and nothing else.
    db.finish_cold(&sealed.shards).unwrap();

    // **The late row is still there.**
    let hot: i64 = db
        .with_read(|conn| {
            let alias = sumimi::service::db::site_alias(&site.id);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(hot, 1, "the row that no shard holds must stay in the hot file");

    // **And the report still counts it** — the hot row and the shards are
    // one table.
    let query = ReportQuery::new(&site.id, TimeRange::last_days(30));
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, 11, "every row is still counted");
}

/// **The web's late rows go into a shard of their own.**
///
/// ⇒ ⇒ **A day that is due is archived** ⇒ ⇒ — and the rows that arrive
/// after it go into a shard of their own ⇒ ⇒ (the older one is never
/// overwritten) ⇒ ⇒ ⇒.
#[test]
fn the_web_late_rows_go_into_a_shard_of_their_own() {
    let directory = Temp::new("cold-web-append");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The first round** — the old days go into their shards.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The producer sends one of those days again.**
    let now = chrono::Utc::now().naive_utc();
    let late = HitBuilder::new(&site.id, "session-late", "visitor-late")
        .url("/late")
        .at(now - chrono::Duration::days(3))
        .build();
    db.write_batch(&[late]).unwrap();

    // **And the seal runs again** — the late row goes into a shard of its
    // own.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The hot file is empty** — every row that is due left it.
    let hot: i64 = db
        .with_read(|conn| {
            let alias = sumimi::service::db::site_alias(&site.id);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    assert_eq!(hot, 0, "the late row left the hot file too");

    // **And the report still counts every row.**
    let query = ReportQuery::new(&site.id, TimeRange::last_days(30));
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, 11, "every row is still counted — none twice");
}

/// **The web's fold does not eat its own result.**
///
/// ⇒ ⇒ **A part is folded into one file** ⇒ ⇒ — and a part that is folded
/// twice (a day that was filled again in between) must not lose its rows to
/// its own result ⇒ ⇒ ⇒.
#[test]
fn the_web_fold_does_not_eat_its_own_result() {
    let directory = Temp::new("cold-web-fold");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();

    // **Two days of one week** ⇒ ⇒ — a Monday and a Tuesday of the week
    // before last ⇒ ⇒ (they share a part ⇒ ⇒ ⇒).
    let now = chrono::Utc::now().naive_utc();
    let monday = (now - chrono::Duration::days(14)).date();
    let monday = monday - chrono::Duration::days(chrono::Datelike::weekday(&monday).num_days_from_monday() as i64);
    let hits: Vec<sumimi::service::models::Hit> = [monday, monday + chrono::Duration::days(1)]
        .iter()
        .enumerate()
        .map(|(index, day)| {
            HitBuilder::new(&site.id, &format!("session-{index}"), "visitor")
                .url("/a")
                .at(day.and_hms_opt(3, 0, 0).unwrap())
                .build()
        })
        .collect();
    db.write_batch(&hits).unwrap();

    // **The seal takes the two days** ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The fold** ⇒ ⇒ — the week's shards become one file ⇒ ⇒ ⇒.
    db.merge_cold(0).unwrap();

    // **The producer sends the first day again** ⇒ ⇒ — so the part has a
    // shard to fold in once more ⇒ ⇒ ⇒.
    let late = HitBuilder::new(&site.id, "session-late", "visitor")
        .url("/late")
        .at(monday.and_hms_opt(4, 0, 0).unwrap())
        .build();
    db.write_batch(&[late]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **And the fold runs again** ⇒ ⇒ ⇒.
    db.merge_cold(0).unwrap();

    // **Every row is still there** ⇒ ⇒ — the fold did not eat the result it
    // had written before ⇒ ⇒ ⇒.
    let query = ReportQuery::new(&site.id, TimeRange::last_days(30));
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, 3, "no row is lost and none is twice");
}

/// **A shard that waits is not starved by the rows that come after it.**
///
/// ⇒ ⇒ **A day that is filled again has both** — a shard that waits (the
/// round before it was interrupted) and rows that are new ⇒ ⇒ ⇒ — **and the
/// waiting shard goes into the round anyway** ⇒ ⇒ ⇒ (it is published and its
/// rows go) ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **Before** ⇒ ⇒ — the waiting shard was only taken when the day had
/// nothing new ⇒ ⇒ — so a day that kept being filled kept it waiting ⇒ ⇒
/// — and the part was never folded ⇒ ⇒ ⇒.
#[test]
fn a_waiting_shard_is_not_starved() {
    let directory = Temp::new("cold-waiting");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The first round** — the shards are written and they wait.
    let first = db.seal_cold(0).unwrap();
    assert!(first.rows > 0, "the old rows should have been sealed");
    assert!(
        !db.cold().has_shards(&site.id),
        "nothing is published until the backup has it"
    );

    // **The producer sends one of those days again** — the day is filled and
    // the shard that waits.
    let now = chrono::Utc::now().naive_utc();
    let late = HitBuilder::new(&site.id, "session-late", "visitor-late")
        .url("/late")
        .at(now - chrono::Duration::days(3))
        .build();
    db.write_batch(&[late]).unwrap();

    // **The second round** — the waiting shards come up again.
    let second = db.seal_cold(0).unwrap();
    assert_eq!(
        second.shards.len(),
        first.shards.len(),
        "the waiting shards are picked up again — not written again"
    );

    // **Now they are published** — the waiting shard too.
    //
    // ⇒ ⇒ **Before** ⇒ ⇒ — a day that was filled again took the waiting
    // shard out of the round ⇒ ⇒ — so nothing was published and the shard
    // waited for ever ⇒ ⇒ ⇒.
    db.finish_cold(&second.shards).unwrap();
    assert!(
        db.cold().has_shards(&site.id),
        "the shards are published"
    );

    // ⇒ ⇒ **Nothing waits any more** ⇒ ⇒ — every waiting shard went into
    // the round ⇒ ⇒ (the day that was filled again did not starve its
    // shard) ⇒ ⇒ ⇒.
    let waiting = |db: &Db| -> usize {
        fn walk(root: &std::path::Path) -> Vec<String> {
            let mut out = Vec::new();
            let mut stack = vec![root.to_path_buf()];
            while let Some(directory) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        stack.push(path);
                    } else {
                        out.push(path.display().to_string());
                    }
                }
            }
            out.sort();
            out
        }
        // **The waiting room** ⇒ ⇒ — the shards that are written but not
        // visible ⇒ ⇒ ⇒.
        walk(&db.cold().site_dir(&site.id))
            .iter()
            .filter(|path| path.contains("/.pending/"))
            .count()
    };
    assert_eq!(
        waiting(&db),
        0,
        "no shard may wait — the day that was filled again did not starve it"
    );

    // **The row that came late is still hot** — it goes into a shard of its
    // own in the next round.
    let hot = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let alias = sumimi::service::db::site_alias(&site.id);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap()
    };
    assert_eq!(hot(&db), 1, "the late row is still in the hot file");

    // **And the report counts every row.**
    let query = ReportQuery::new(&site.id, TimeRange::last_days(30));
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, 11, "every row is still counted — none twice");

    // **The third round** — the late row goes into a shard of its own.
    let third = db.seal_cold(0).unwrap();
    db.finish_cold(&third.shards).unwrap();
    assert_eq!(hot(&db), 0, "the hot file is empty");
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, 11, "every row is still counted — none twice");
}

/// **The web's cold tier holds a history.**
///
/// ⇒ ⇒ **The rows are counted** ⇒ ⇒ — the ones in the hot file and the ones
/// in the shards ⇒ ⇒ ⇒ — **and they are the ones that were written** ⇒ ⇒
/// ⇒ — and the report says the same ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **This is the web's gate** ⇒ ⇒ — the drill covers the telemetry (the
/// shell one sends the OTel data) ⇒ ⇒ ⇒ — and the web's rows can only be
/// old through the seed or a direct write ⇒ ⇒ ⇒ (the collect endpoint
/// stamps the server's clock ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
#[test]
fn the_web_cold_tier_holds_a_history() {
    let directory = Temp::new("cold-web-history");
    let db = Db::open(&directory.0.join("data.duckdb"), "256MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();

    // **Thirty days of traffic** ⇒ ⇒ — six thousand rows ⇒ ⇒ ⇒.
    let now = chrono::Utc::now().naive_utc();
    let mut hits = Vec::new();
    for day in 0..30i64 {
        for index in 0..200 {
            hits.push(
                HitBuilder::new(&site.id, &format!("session-{day}-{index}"), "visitor")
                    .url(if index % 3 == 0 { "/a" } else { "/b" })
                    .at(now - chrono::Duration::days(3 + day % 20))
                    .build(),
            );
        }
    }
    db.write_batch(&hits).unwrap();
    let written = hits.len();

    let hot = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let alias = sumimi::service::db::site_alias(&site.id);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap()
    };
    let shards = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let mut count = 0;
            let mut parts: Vec<std::path::PathBuf> =
                vec![db.cold().site_dir(&site.id)];
            while let Some(directory) = parts.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        parts.push(path);
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) != Some("parquet") {
                        continue;
                    }
                    let file = path.to_string_lossy().replace('\'', "''");
                    let rows: i64 = conn
                        .query_row(
                            &format!("SELECT count(*) FROM read_parquet('{file}')"),
                            [],
                            |row| row.get(0),
                        )
                        .unwrap_or(0);
                    count += rows;
                }
            }
            Ok(count)
        })
        .unwrap()
    };

    // **The seal and the delete** ⇒ ⇒ — what the server's job does ⇒ ⇒ ⇒.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **Every row is somewhere** ⇒ ⇒ — the hot file or a shard ⇒ ⇒ ⇒.
    assert_eq!(
        hot(&db) + shards(&db),
        written as i64,
        "every row that was written is still there"
    );

    // **The hot file is empty** ⇒ ⇒ — the days that were due left it ⇒ ⇒ ⇒.
    assert_eq!(hot(&db), 0, "the hot file is empty");

    // **And the report counts them all** ⇒ ⇒ — the shards and the hot file
    // are one table ⇒ ⇒ ⇒.
    let query = ReportQuery::new(&site.id, TimeRange::last_days(60));
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, written as i64, "the report counts every row");

    // **The fold** ⇒ ⇒ — the weeks become one file each ⇒ ⇒ ⇒ — and the rows
    // are still there ⇒ ⇒ ⇒.
    db.merge_cold(0).unwrap();
    assert_eq!(
        hot(&db) + shards(&db),
        written as i64,
        "the fold did not eat a row"
    );
    let pageviews = db.summary(&query).unwrap().pageviews;
    assert_eq!(pageviews, written as i64, "the report still counts every row");
}

/// **The rows of a site — the two books.**
///
/// ⇒ ⇒ **The hot file and the shards** ⇒ ⇒ — the rows that are somewhere
/// ⇒ ⇒ ⇒ — so the sum of the two is the number of rows that exist ⇒ ⇒ ⇒.
fn books_site(db: &Db, site: &str) -> (i64, i64) {
    let hot = db
        .with_read(|conn| {
            let alias = sumimi::service::db::site_alias(site);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap();
    let shards = db
        .with_read(|conn| {
            let mut count = 0;
            let mut parts: Vec<std::path::PathBuf> = vec![db.cold().site_dir(site)];
            while let Some(directory) = parts.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        parts.push(path);
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) != Some("parquet") {
                        continue;
                    }
                    let file = path.to_string_lossy().replace('\'', "''");
                    let rows: i64 = conn
                        .query_row(
                            &format!("SELECT count(*) FROM read_parquet('{file}')"),
                            [],
                            |row| row.get(0),
                        )
                        .unwrap_or(0);
                    count += rows;
                }
            }
            Ok(count)
        })
        .unwrap();
    (hot, shards)
}

/// **The rows of the telemetry — the two books.**
fn books_otel(db: &Db, org: &str) -> (i64, i64) {
    let hot = db
        .with_read(|conn| {
            let alias = sumimi::service::db::org_alias(org);
            let mut count = 0;
            for table in ["otel_log", "otel_metric", "otel_span", "otel_profile"] {
                let rows: i64 = conn
                    .query_row(
                        &format!("SELECT count(*) FROM {alias}.{table}"),
                        [],
                        |row| row.get(0),
                    )
                    .unwrap_or(0);
                count += rows;
            }
            Ok(count)
        })
        .unwrap();
    let shards = db
        .with_read(|conn| {
            let mut count = 0;
            let mut parts: Vec<std::path::PathBuf> = vec![db.cold().otel_dir(org)];
            while let Some(directory) = parts.pop() {
                let Ok(entries) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        parts.push(path);
                        continue;
                    }
                    if path.extension().and_then(|e| e.to_str()) != Some("parquet") {
                        continue;
                    }
                    let file = path.to_string_lossy().replace('\'', "''");
                    let rows: i64 = conn
                        .query_row(
                            &format!("SELECT count(*) FROM read_parquet('{file}')"),
                            [],
                            |row| row.get(0),
                        )
                        .unwrap_or(0);
                    count += rows;
                }
            }
            Ok(count)
        })
        .unwrap();
    (hot, shards)
}

/// **A crash between the delete and the publication is repaired.**
///
/// ⇒ ⇒ **The rows are gone and the shard waits** ⇒ ⇒ — that is the window a
/// crash can leave ⇒ ⇒ ⇒ — **and the next round must publish it** ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **Before** ⇒ ⇒ — the day has no rows left ⇒ ⇒ ⇒ — so the seal never
/// came to it again ⇒ ⇒ ⇒ — and the shard waited for ever ⇒ ⇒ ⇒.
#[test]
fn a_crash_between_the_delete_and_the_publication_is_repaired() {
    let directory = Temp::new("cold-crash");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The round** — the shard is written, the rows go, it is published.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    let query = ReportQuery::new(&site.id, TimeRange::last_days(30));
    assert_eq!(db.summary(&query).unwrap().pageviews, 10, "the rows are there");

    // **The crash** — the shard goes back to the waiting room, but its rows
    // are already gone from the hot file.
    for shard in &sealed.shards {
        let published = db.cold().site_dir(&site.id).join(&shard.relative);
        let part = sumimi::service::cold::part_start(shard.start.date());
        let waiting = db
            .cold()
            .pending_dir(&site.id, part)
            .join(published.file_name().unwrap());
        std::fs::rename(&published, &waiting).unwrap();
    }

    // **The rows are not visible** — they are in the waiting room ⇒ ⇒ ⇒.
    assert_eq!(
        db.summary(&query).unwrap().pageviews,
        0,
        "the rows are in the waiting room — they are not visible"
    );
    assert_eq!(
        books_site(&db, &site.id),
        (0, 10),
        "and they are in the waiting room — on the disk, but not visible"
    );

    // **The next round** — the day is looked at even though it has no rows.
    let second = db.seal_cold(0).unwrap();
    assert!(
        !second.shards.is_empty(),
        "the waiting shard is picked up again"
    );
    db.finish_cold(&second.shards).unwrap();

    // **And the rows are back** — none lost ⇒ ⇒ ⇒.
    assert_eq!(db.summary(&query).unwrap().pageviews, 10, "the rows are back");
    let (hot, shards) = books_site(&db, &site.id);
    assert_eq!(hot + shards, 10, "every row is somewhere");
}

/// **No row is lost across many rounds.**
///
/// ⇒ ⇒ **The red line** ⇒ ⇒ — the rows that were written are the rows that
/// exist ⇒ ⇒ ⇒ — **and they are counted once** ⇒ ⇒ ⇒ — and the report says
/// the same number after every round ⇒ ⇒ ⇒.
#[test]
fn no_row_is_lost_across_many_rounds() {
    let directory = Temp::new("cold-soak");
    let db = Db::open(&directory.0.join("data.duckdb"), "256MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();

    let now = chrono::Utc::now().naive_utc();
    let query = ReportQuery::new(&site.id, TimeRange::last_days(60));
    let mut written = 0i64;
    let mut before = 0i64;

    for round in 0..12i64 {
        // **The round's rows** — over ten days, some of them still open.
        let mut hits = Vec::new();
        for index in 0..40 {
            let day = (round + index % 10) % 8;
            hits.push(
                HitBuilder::new(
                    &site.id,
                    &format!("session-{round}-{index}"),
                    &format!("visitor-{}", index % 5),
                )
                .url(if index % 2 == 0 { "/a" } else { "/b" })
                .at(now - chrono::Duration::days(day))
                .build(),
            );
        }
        db.write_batch(&hits).unwrap();
        written += hits.len() as i64;

        // **The report before the round** — the rows are in the hot file ⇒ ⇒
        // ⇒.
        before = db.summary(&query).unwrap().pageviews;

        // **The round** — the seal and the delete.
        let sealed = db.seal_cold(0).unwrap();
        db.finish_cold(&sealed.shards).unwrap();

        // **The books** — the rows that were written are the rows that exist.
        let (hot, shards) = books_site(&db, &site.id);
        assert_eq!(
            hot + shards,
            written,
            "round {round}: every row that was written is somewhere"
        );
        // ⇒ ⇒ **The report does not move** ⇒ ⇒ — the rows went from the hot
        // file into the shards ⇒ ⇒ ⇒ — and they are counted once ⇒ ⇒ ⇒.
        assert_eq!(
            db.summary(&query).unwrap().pageviews,
            before,
            "round {round}: the report says the same after the round"
        );
    }

    // **The fold** — and the rows are still there.
    db.merge_cold(0).unwrap();
    let (hot, shards) = books_site(&db, &site.id);
    assert_eq!(hot + shards, written, "the fold did not eat a row");
    let after = db.summary(&query).unwrap().pageviews;
    assert_eq!(after, before, "the report still says the same");
}

/// **The same for the telemetry.**
#[test]
fn no_telemetry_row_is_lost_across_many_rounds() {
    let directory = Temp::new("cold-soak-otel");
    let db = Db::open(&directory.0.join("data.duckdb"), "256MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let mut written = 0i64;

    for round in 0..8i64 {
        // **The round's rows** — over six days, some of them still open.
        let mut resources = Vec::new();
        let mut logs = Vec::new();
        let mut metrics = Vec::new();
        let mut spans = Vec::new();
        for index in 0..20 {
            let at = (now - chrono::Duration::days((round + index % 6) % 5))
                .and_utc()
                .timestamp()
                * 1_000_000_000
                + index * 1_000_000;
            let (one_resource, mut one, mut point, mut span) = telemetry(at);
            one[0].body = Some(format!("round {round} record {index}"));
            point[0].value = Some(index as f64);
            span[0].name = format!("round {round}");
            resources.extend(one_resource);
            logs.extend(one);
            metrics.extend(point);
            spans.extend(span);
        }
        db.write_otel(ORG, &resources, &logs, &metrics, &spans, &[]).unwrap();
        written += (logs.len() + metrics.len() + spans.len()) as i64;

        // **The round** — the seal and the delete.
        let sealed = db.seal_cold(0).unwrap();
        db.finish_cold(&sealed.shards).unwrap();

        // **The books** — the rows that were written are the rows that exist.
        let (hot, shards) = books_otel(&db, ORG);
        assert_eq!(
            hot + shards,
            written,
            "round {round}: every row that was written is somewhere"
        );
    }

    // **The fold** — and the rows are still there.
    db.merge_cold(0).unwrap();
    let (hot, shards) = books_otel(&db, ORG);
    assert_eq!(hot + shards, written, "the fold did not eat a row");
}

/// **The revenue goes into a shard and comes back.**
///
/// ⇒ ⇒ **The revenue has its own table** ⇒ ⇒ — and its own key ⇒ ⇒ ⇒ — so
/// the delete that follows its shard is a different one ⇒ ⇒ ⇒.
#[test]
fn the_revenue_goes_into_a_shard_and_comes_back() {
    let directory = Temp::new("cold-revenue");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();

    let now = chrono::Utc::now().naive_utc();
    let records: Vec<sumimi::service::models::Revenue> = (0..10)
        .map(|index| sumimi::service::models::Revenue {
            website_id: site.id.clone(),
            visit_id: None,
            event_id: None,
            event_name: Some("order".to_string()),
            currency: "USD".to_string(),
            revenue: 10.0 + index as f64,
            created_at: now - chrono::Duration::days(3 + index % 3),
        })
        .collect();
    db.write_revenue(&records).unwrap();

    let hot = |db: &Db| -> i64 {
        db.with_read(|conn| {
            let alias = sumimi::service::db::site_alias(&site.id);
            conn.query_row(
                &format!("SELECT count(*) FROM {alias}.revenue"),
                [],
                |row| row.get::<_, i64>(0),
            )
            .map_err(Into::into)
        })
        .unwrap()
    };

    // **The round** — the revenue goes into its own shard.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    assert_eq!(hot(&db), 0, "the revenue left the hot file");

    // **The shards hold it** — all ten records.
    let shards: i64 = db
        .with_read(|conn| {
            let glob = db
                .cold()
                .site_dir(&site.id)
                .join("part=*")
                .join("revenue.sumimi.*.parquet")
                .to_string_lossy()
                .replace('\'', "''");
            Ok(conn
                .query_row(
                    &format!("SELECT count(*) FROM read_parquet('{glob}')"),
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap_or(0))
        })
        .unwrap();
    assert_eq!(shards, 10, "the shards hold every record");
}

/// **The profiles go into a shard and come back.**
///
/// ⇒ ⇒ **The fourth signal has its own table** ⇒ ⇒ — and the cold tier
/// takes it like the other three ⇒ ⇒ ⇒.
#[test]
fn the_profiles_go_into_a_shard_and_come_back() {
    let directory = Temp::new("cold-profiles");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let at = (now - chrono::Duration::days(3)).and_utc().timestamp() * 1_000_000_000;
    let resource = sumimi::service::otel::OtelResource {
        resource_id: "res-1".to_string(),
        kind: "service".to_string(),
        ..Default::default()
    };
    let profile = sumimi::service::otel::OtelProfile {
        resource_id: "res-1".to_string(),
        scope_name: Some("sumimi".to_string()),
        profile_id: "00112233445566778899aabbccddeeff".to_string(),
        start_timestamp: at,
        duration_nanos: Some(1_000_000),
        ..Default::default()
    };
    db.write_otel(
        ORG,
        &[resource],
        &[],
        &[],
        &[],
        &[profile],
    )
    .unwrap();

    // **The round** — the profile goes into a shard.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();

    // **The hot file is empty** — and the shard holds it.
    let (hot, shards) = books_otel(&db, ORG);
    assert_eq!(hot, 0, "the profile left the hot file");
    assert_eq!(shards, 1, "the shard holds the profile");
}

/// **A round without new rows changes nothing.**
///
/// ⇒ ⇒ **The seal is idempotent** ⇒ ⇒ — a day that is archived and has no
/// rows any more is not archived again ⇒ ⇒ ⇒ — and no second shard is
/// written ⇒ ⇒ ⇒.
#[test]
fn a_round_without_new_rows_changes_nothing() {
    let directory = Temp::new("cold-idempotent");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let site = db.create_website("Example", None, 0, None, sumimi::service::db::NO_ORG).unwrap();
    db.write_batch(&old_hits(&site.id)).unwrap();

    // **The first round** — the days go into their shards.
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    let (hot, shards) = books_site(&db, &site.id);
    assert_eq!(hot + shards, 10, "every row is somewhere");

    // **The second round** — nothing is due, so nothing is written.
    let second = db.seal_cold(0).unwrap();
    assert_eq!(second.shards.len(), 0, "no day is due any more");
    assert_eq!(second.rows, 0, "and no row is sealed");

    // **And the rows are where they were** — not twice.
    let (hot, shards) = books_site(&db, &site.id);
    assert_eq!(hot + shards, 10, "every row is still somewhere — once");
}
