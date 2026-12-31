//! The reconciliation: **Umami's own SQL**, run against **our** view.
//!
//! The view `website_event` is what Umami's tools read (see
//! `sumimi::service::postgres`). Its point is that a query written for
//! Umami runs **unchanged** on our rows and gets **our** numbers — so the
//! numbers of two implementations can be compared without either of them
//! being rewritten.
//!
//! ⇒ ⇒ The proof is not "the view has the right columns" — it is that the
//! five numbers of Umami's summary query, run on the view, are **the same
//! numbers** the shared statements give when they read the `event` table.
//!
//! **The SQL is Umami's, transcribed** from `src/queries/sql/getWebsiteStats.ts`
//! (umami-software/umami, master, read on 2026-11-16). Only the placeholders
//! are spelled the way PostgreSQL wants them, and the `website_id` is the one
//! the view holds.
//!
//! The connection comes from `SUMIMI_TEST_PG`
//! (`postgres://user:pass@host:port/db`); without it the test says so and
//! passes — a missing server is not a failure, but it is never silent.

use sumimi::service::postgres::PostgresBackend;
use sumimi::service::testing;
use sumimi::service::models::Hit;
use sumimi::service::storage::{ReportQuery, Storage};

/// How many visitors a day the dataset has.
const VISITORS_PER_DAY: i64 = 25;

/// Umami's summary query, transcribed from `getWebsiteStats.ts`.
///
/// **The default path** — the one without event filters. It is the query the
/// dashboard's headline numbers come from.
///
/// The five numbers it returns: the page views, the visitors, the visits, the
/// bounces and the total time.
const UMAMI_STATS: &str = r#"
SELECT
  cast(coalesce(sum(t.c), 0) as bigint) as "pageviews",
  count(distinct t.session_id) as "visitors",
  count(distinct t.visit_id) as "visits",
  coalesce(sum(case when t.c = 1 and t.has_custom_event = 0 then 1 else 0 end), 0) as "bounces",
  cast(coalesce(sum(floor(extract(epoch from (t.max_time - t.min_time)))), 0) as bigint) as "totaltime"
FROM (
  SELECT
    website_event.session_id,
    website_event.visit_id,
    sum(case when website_event.event_type NOT IN (2, 5) then 1 else 0 end) as "c",
    min(case when website_event.event_type NOT IN (2, 5) then website_event.created_at end) as "min_time",
    max(case when website_event.event_type NOT IN (2, 5) then website_event.created_at end) as "max_time",
    max(case when website_event.event_type = 2 then 1 else 0 end) as "has_custom_event"
  FROM website_event
  WHERE website_event.website_id = $1::uuid
    AND website_event.created_at BETWEEN $2::timestamptz AND $3::timestamptz
    AND website_event.event_type != 5
  GROUP BY 1, 2
  HAVING sum(case when website_event.event_type NOT IN (2, 5) then 1 else 0 end) > 0
) as t
"#;

/// The five numbers of the summary.
#[derive(Debug, PartialEq)]
struct Stats {
    pageviews: i64,
    visitors: i64,
    visits: i64,
    bounces: i64,
    totaltime: i64,
}

/// Umami's SQL, run on our view.
///
/// The five numbers are read by their **name** — the order of the columns is
/// Umami's, and the test does not depend on it.
fn umami_stats(
    backend: &PostgresBackend,
    website_id: &str,
    from: chrono::NaiveDateTime,
    to: chrono::NaiveDateTime,
) -> Stats {
    backend
        .with(|client| async move {
            // The website id, as the view spells it: `md5(text)::uuid`.
            //
            // The digest is asked of the database itself — the `md5` crate is
            // not in the tree, and the point is that the **same** expression
            // that the view uses is the one that names the site here.
            let id: uuid::Uuid = client
                .query_one("SELECT md5($1::text)::uuid", &[&website_id])
                .await?
                .get(0);
            let row = client
                .query_one(
                    UMAMI_STATS,
                    &[&id, &from.and_utc(), &to.and_utc()],
                )
                .await?;
            Ok(Stats {
                pageviews: row.get(0),
                visitors: row.get(1),
                visits: row.get(2),
                bounces: row.get(3),
                totaltime: row.get(4),
            })
        })
        .unwrap()
}

/// The five numbers, as the shared statements give them.
///
/// **This is the other side of the comparison**: the same five numbers, read
/// with the statements of the shared layer (see `sumimi::service::query`) —
/// the ones every backend uses.
fn our_stats(backend: &PostgresBackend, query: &ReportQuery) -> Stats {
    let summary = backend.summary(query).unwrap();
    // The shared layer reports the **average** visit length; Umami reports the
    // **total**. The total is the average times the visits.
    Stats {
        pageviews: summary.pageviews,
        visitors: summary.visitors,
        visits: summary.views,
        bounces: summary.bounces,
        totaltime: (summary.visit_duration * summary.views as f64).round() as i64,
    }
}

/// Umami's SQL, run on our view, gives **our** numbers.
///
/// The five numbers — the page views, the visitors, the visits, the bounces
/// and the total time — are the same whether they are read with Umami's
/// statement or with ours.
#[test]
fn umamis_sql_on_our_view_gives_our_numbers() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        ensure_database(&url, "sumimi_view_stats").await;
    });
    let url = sibling_database(&url, "sumimi_view_stats");

    let backend = PostgresBackend::connect(&url).unwrap();
    backend.reset().unwrap();
    let dataset = testing::prepare(&backend, VISITORS_PER_DAY).unwrap();

    let website_id = dataset.websites[0].id.clone();
    let hits: Vec<Hit> = dataset
        .hits
        .iter()
        .filter(|hit| hit.website_id == website_id)
        .cloned()
        .collect();
    for chunk in hits.chunks(1000) {
        backend.write_batch(chunk).unwrap();
    }
    assert!(!hits.is_empty(), "the dataset must not be empty");

    // The window of the first site: the whole of its traffic.
    let window = dataset
        .windows
        .iter()
        .find(|window| window.website_id == website_id)
        .expect("the first site has a window");
    let query = ReportQuery::new(&website_id, window.range);

    let theirs = umami_stats(&backend, &website_id, window.range.start, window.range.end);
    let ours = our_stats(&backend, &query);

    assert_eq!(
        theirs.pageviews, ours.pageviews,
        "the page views differ: Umami's SQL says {}, ours says {}",
        theirs.pageviews, ours.pageviews
    );
    assert_eq!(
        theirs.visitors, ours.visitors,
        "the visitors differ: Umami's SQL says {}, ours says {}",
        theirs.visitors, ours.visitors
    );
    assert_eq!(
        theirs.visits, ours.visits,
        "the visits differ: Umami's SQL says {}, ours says {}",
        theirs.visits, ours.visits
    );
    assert_eq!(
        theirs.bounces, ours.bounces,
        "the bounces differ: Umami's SQL says {}, ours says {}",
        theirs.bounces, ours.bounces
    );
    assert_eq!(
        theirs.totaltime, ours.totaltime,
        "the total time differs: Umami's SQL says {}, ours says {}",
        theirs.totaltime, ours.totaltime
    );

    println!(
        "pageviews {}, visitors {}, visits {}, bounces {}, total time {}s — \
         Umami's SQL and ours agree",
        theirs.pageviews, theirs.visitors, theirs.visits, theirs.bounces, theirs.totaltime
    );
}

/// The view is **Umami's shape**: the names and the types it expects.
#[test]
fn the_view_has_umamis_shape() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };

    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        ensure_database(&url, "sumimi_view_shape").await;
    });
    let url = sibling_database(&url, "sumimi_view_shape");

    let backend = PostgresBackend::connect(&url).unwrap();
    backend.reset().unwrap();

    backend
        .with(|client| async move {
            // The columns Umami's queries name, with the types they expect.
            for (name, expected) in [
                ("event_id", "uuid"),
                ("website_id", "uuid"),
                ("session_id", "uuid"),
                ("visit_id", "uuid"),
                ("created_at", "timestamp with time zone"),
                ("url_path", "text"),
                ("page_title", "text"),
                ("referrer_domain", "text"),
                ("li_fat_id", "text"),
                ("event_type", "integer"),
                ("event_name", "text"),
                ("hostname", "text"),
                ("lcp", "numeric(10,1)"),
                ("inp", "numeric(10,1)"),
                ("cls", "numeric(10,4)"),
                ("fcp", "numeric(10,1)"),
                ("ttfb", "numeric(10,1)"),
            ] {
                let actual: String = client
                    .query_one(
                        "SELECT format_type(a.atttypid, a.atttypmod)
                         FROM pg_attribute a
                         JOIN pg_class c ON c.oid = a.attrelid
                         JOIN pg_namespace n ON n.oid = c.relnamespace
                         WHERE c.relname = 'website_event' AND n.nspname = 'public'
                           AND a.attname = $1 AND a.attnum > 0 AND NOT a.attisdropped",
                        &[&name],
                    )
                    .await?
                    .get(0);
                assert_eq!(actual, expected, "the column `{name}` has the wrong type");
            }

            // The table is still ours — the view is a **view**, not a second
            // copy of the facts.
            //
            // `relkind` is a one-byte type, so it is cast to text before it is
            // read.
            let kind: String = client
                .query_one(
                    "SELECT c.relkind::text FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE c.relname = 'website_event' AND n.nspname = 'public'",
                    &[],
                )
                .await?
                .get(0);
            assert_eq!(kind, "v", "the website_event is a view, not a table");
            Ok(())
        })
        .unwrap();
}

/// The two databases that hold the same rows — ours and Umami's — give the
/// same five numbers.
///
/// This is the strongest form of the claim: not "our view agrees with our
/// table", but "**Umami's own table**, written from the same hits, gives the
/// same numbers as ours".
#[test]
fn umamis_own_database_gives_the_same_numbers() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };

    // Two databases of their own: our backend and Umami's tables both have a
    // table called `website`.
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        ensure_database(&url, "sumimi_view_ours").await;
        ensure_database(&url, "sumimi_view_theirs").await;
    });
    let our_url = sibling_database(&url, "sumimi_view_ours");
    let their_url = sibling_database(&url, "sumimi_view_theirs");

    // Our side.
    let backend = PostgresBackend::connect(&our_url).unwrap();
    backend.reset().unwrap();
    let dataset = testing::prepare(&backend, VISITORS_PER_DAY).unwrap();
    let website_id = dataset.websites[0].id.clone();
    let hits: Vec<Hit> = dataset
        .hits
        .iter()
        .filter(|hit| hit.website_id == website_id)
        .cloned()
        .collect();
    for chunk in hits.chunks(1000) {
        backend.write_batch(chunk).unwrap();
    }

    // Their side: the same hits, in Umami's tables.
    let their_pool = runtime.block_on(async {
        let pool = sumimi::service::testing::umami::connect(&their_url).await.unwrap();
        sumimi::service::testing::umami::reset(&pool).await.unwrap();
        let sites: Vec<(&str, &str, &str)> = testing::SITES
            .iter()
            .enumerate()
            .map(|(index, (name, domain))| {
                (dataset.websites[index].id.as_str(), *name, *domain)
            })
            .collect();
        sumimi::service::testing::umami::create_websites(&pool, &sites)
            .await
            .unwrap();
        sumimi::service::testing::umami::write(&pool, &hits).await.unwrap();
        pool
    });

    let window = dataset
        .windows
        .iter()
        .find(|window| window.website_id == website_id)
        .expect("the first site has a window");

    // Their numbers: Umami's statement, on Umami's table.
    let theirs = runtime.block_on(async {
        let client = their_pool.get().await.unwrap();
        // The id on **their** side is the uuid the fixture wrote — the same
        // one our view derives, because the fixture derives it from ours.
        let id: uuid::Uuid = client
            .query_one("SELECT website_id FROM website LIMIT 1", &[])
            .await
            .unwrap()
            .get(0);
        let row = client
            .query_one(
                UMAMI_STATS,
                &[&id, &window.range.start.and_utc(), &window.range.end.and_utc()],
            )
            .await
            .unwrap();
        Stats {
            pageviews: row.get(0),
            visitors: row.get(1),
            visits: row.get(2),
            bounces: row.get(3),
            totaltime: row.get(4),
        }
    });

    // Ours: the same statement, on our view.
    let ours = umami_stats(&backend, &website_id, window.range.start, window.range.end);

    assert_eq!(
        theirs, ours,
        "Umami's numbers and ours differ — the view does not read as one table"
    );

    println!(
        "both sides say the same: pageviews {}, visitors {}, visits {}, bounces {}, total time {}s",
        ours.pageviews, ours.visitors, ours.visits, ours.bounces, ours.totaltime
    );
}

/// The URL of the database next to this one.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// Make sure the database exists.
async fn ensure_database(url: &str, name: &str) {
    let admin = sibling_database(url, "postgres");
    let Ok((client, connection)) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await else {
        eprintln!("skipped: the server at {admin} does not answer");
        return;
    };
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let _ = client
        .batch_execute(&format!("CREATE DATABASE {name}"))
        .await;
}
