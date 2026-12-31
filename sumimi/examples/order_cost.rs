//! **导出的顺序对 Parquet 有多贵** —— 同一批行，几种排序摆在一起。
//!
//! ClickHouse 的排序键是 `(website_id, toDate(created_at), session_start, visit_id)`
//! ⇒ ⇒ **一个访问的行挨在一起** ⇒ ⇒ `session_start` 在一段里是常量（rle ⇒ 极小）⇒ ⇒
//! `visit_id` 整段重复（字典 ⇒ 极小）⇒ ⇒ `created_at` 在访问内单调（delta ⇒ 小）。
//!
//! 我们的 Parquet 现在按 `created_at` 排 ⇒ ⇒ **一个访问的行被别的访问插在中间**
//! ⇒ ⇒ `session_start` 每三行就跳一次（而且会往回跳 ⇒ delta 用不上）⇒ ⇒
//! `visit_id` 每行都不同。
//!
//! 这个程序量三件事：
//!
//! 1. 同一批行，按几种排序各写一份 Parquet ⇒ ⇒ **盘上多少**；
//! 2. 每份的**读**（计数 + 两个 distinct + 按天的过滤）⇒ ⇒ 排序对读有没有用；
//! 3. **同一批行进 ClickHouse** ⇒ ⇒ 它那份 part 多少字节（它的排序键是表定义的一部分）。
//!
//! ```bash
//! # 造一批行（合成的那批，与 bench_cold 同一份）
//! cargo run --release --example order_cost -p sumimi-service -- 1000000
//!
//! # 或者量真的搬进来的那批行
//! cargo run --release --example order_cost -p sumimi-service -- --source '/tmp/…/data/*.parquet'
//! ```

use std::time::Instant;

use duckdb::Connection;
use sumimi::service::models::Hit;
use sumimi::service::schema::{Column, EVENT};
use sumimi::service::storage::Storage;

/// **The orderings under test** — the key of ClickHouse's table is one of them.
const ORDERS: &[(&str, &str)] = &[
    ("created_at (today)", "created_at"),
    ("website_id, created_at", "website_id, created_at"),
    (
        "the key of clickhouse",
        "website_id, date_trunc('day', created_at), \
         ifNull(session_start, TIMESTAMP '1970-01-01'), visit_id",
    ),
    (
        "that key plus created_at",
        "website_id, date_trunc('day', created_at), \
         ifNull(session_start, TIMESTAMP '1970-01-01'), visit_id, created_at",
    ),
    // **The owner's shape** —— the day first (the compromise), then the visit
    // (the grouping), then the event (the order inside the visit ⇒ the ids
    // stay dense ⇒ the columns compress).
    ("day, visit_id, event_id", "date_trunc('day', created_at), visit_id, event_id"),
    ("visit_id, event_id", "visit_id, event_id"),
    ("day, visit_id, event_id, session_start", "date_trunc('day', created_at), visit_id, event_id, session_start"),
];

/// **The hits** — `count` of them, spread over ninety days.
fn hits(site: &str, count: i64) -> Vec<Hit> {
    let start = chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .map(|d| d.naive_utc())
        .unwrap();
    (0..count)
        .map(|index| {
            let session = index / 3;
            let visitor = index / 9;
            sumimi::service::testing::HitBuilder::new(
                site,
                &format!("session-{session}"),
                &format!("visitor-{visitor}"),
            )
            .at(start + chrono::Duration::seconds(index % (90 * 86_400)))
            .url(format!("/page-{}", index % 50))
            .referrer("news.ycombinator.com")
            .browser("Chrome")
            .os("macOS")
            .region("DE")
            .city("Berlin")
            .build()
        })
        .collect()
}

/// **The field ids** — the same ones the shards carry (the top level's).
fn field_ids(columns: &[Column]) -> String {
    columns
        .iter()
        .enumerate()
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect::<Vec<_>>()
        .join(", ")
}

/// **The columns of the event table**, in our shape.
fn projection() -> String {
    EVENT.iter()
        .map(|column| column.name)
        .collect::<Vec<_>>()
        .join(", ")
}


/// **The rows, with the ids as they are** — or with **random** ones.
///
/// **The random ones** are what isolates the order: the event id is a fresh
/// random one per row, the visit id a fresh random one per visit (the same
/// for every row of that visit) ⇒ ⇒ the ids carry no order of their own ⇒ ⇒
/// whatever the file saves is the order's doing.
fn rows_with_ids(rows: &str, random: bool) -> String {
    if !random {
        return rows.to_string();
    }
    let columns = EVENT
        .iter()
        .map(|column| match column.name {
            "event_id" => "uuid() AS event_id".to_string(),
            "visit_id" => "min(uuid()) OVER (PARTITION BY visit_id) AS visit_id".to_string(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ");
    format!("(SELECT {columns} FROM {rows})")
}


/// **A burst** —— 很多访问在同一个短窗口里进来 ⇒ ⇒ 它们的行互相交错。
///
/// **The rows are the real ones**, re-timed into a burst and **given their
/// ids again** (the counters, in the new arrival order) ⇒ ⇒ the invariant
/// holds (the ids are ordered by arrival) ⇒ ⇒ what is left is the order of
/// the rows themselves.
///
/// **The burst is the worst case** for a pure-time order: the visits of the
/// same moment are interleaved ⇒ ⇒ a visit's rows are scattered across the
/// whole window.
fn burst(rows: &str) -> String {
    let columns = EVENT
        .iter()
        .map(|column| match column.name {
            "event_id" => "CAST(unhex('00000000000000000001' || lpad(hex(n.arr), 12, '0')) AS UUID) AS event_id"
                .to_string(),
            "visit_id" => "CAST(unhex('00000000000000000002' || lpad(hex(n.visit_no), 12, '0')) AS UUID) AS visit_id"
                .to_string(),
            "created_at" => "n.burst_at AS created_at".to_string(),
            "session_start" => "n.first_at AS session_start".to_string(),
            other => format!("n.{other}"),
        })
        .collect::<Vec<_>>()
        .join(", ");
    let sql = "(WITH base AS (SELECT *, row_number() OVER (PARTITION BY visit_id ORDER BY created_at, event_id) AS seq_in_visit FROM {rows}), timed AS (SELECT *, TIMESTAMP '2026-06-01 00:00:00' + to_seconds(seq_in_visit * 30 + (hash(visit_id) % 30)) AS burst_at FROM base), visits AS (SELECT visit_id, min(burst_at) AS first_at FROM timed GROUP BY visit_id), numbered AS (SELECT t.*, v.first_at AS first_at, row_number() OVER (ORDER BY t.burst_at, t.seq_in_visit, t.visit_id) AS arr, dense_rank() OVER (ORDER BY v.first_at, v.visit_id) AS visit_no FROM timed t JOIN visits v ON v.visit_id = t.visit_id) SELECT {columns} FROM numbered n)";
    sql.replace("{rows}", rows).replace("{columns}", &columns)

}

/// **The Parquet files, one per ordering** — and the reads on them.
fn measure(conn: &Connection, from: &str, rows: i64, root: &std::path::Path) -> anyhow::Result<()> {
    let ids = field_ids(EVENT);
    let columns = projection();

    println!("{:<32} {:>14} {:>9} {:>10}", "ordering", "bytes", "B/row", "write");
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    for (name, order) in ORDERS {
        let file = root.join(format!("{}.parquet", name.replace([' ', ','], "_")));
        let started = Instant::now();
        conn.execute_batch(&format!(
            "COPY (SELECT {columns} FROM {from} ORDER BY {order}) \
             TO '{path}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{ids}}})",
            path = file.to_string_lossy().replace('\'', "''"),
        ))?;
        let bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        println!(
            "{name:<32} {bytes:>14} {:>9.1} {:>9.1} s",
            bytes as f64 / rows as f64,
            started.elapsed().as_secs_f64()
        );
        files.push((name.to_string(), file));
    }

    println!();
    println!(
        "{:<32} {:>12} {:>10}",
        "ordering", "count+distinct", "a day"
    );
    for (name, file) in &files {
        let path = file.to_string_lossy().to_string();
        let started = Instant::now();
        let (count, visits, visitors): (i64, i64, i64) = conn.query_row(
            &format!(
                "SELECT count(*), count(DISTINCT visit_id), count(DISTINCT session_id) \
                 FROM read_parquet('{path}')"
            ),
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let all = started.elapsed();
        let started = Instant::now();
        let day: i64 = conn.query_row(
            &format!(
                "SELECT count(*) FROM read_parquet('{path}') \
                 WHERE created_at >= TIMESTAMP '2026-06-01' AND created_at < TIMESTAMP '2026-06-08'"
            ),
            [],
            |row| row.get(0),
        )?;
        let one_day = started.elapsed();
        println!(
            "{name:<32} {:>9.3} s {:>9.3} s   ({count}/{visits}/{visitors}, a day {day})",
            all.as_secs_f64(),
            one_day.as_secs_f64()
        );
    }
    Ok(())
}


fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut count: i64 = 1_000_000;
    let mut source: Option<String> = None;
    let mut random = false;
    let mut burst_mode = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--source" => source = args.next(),
            "--burst" => burst_mode = true,
            "--ids" => {
                let value = args.next().unwrap_or_default();
                random = value == "random";
            }
            other => {
                if let Ok(value) = other.parse() {
                    count = value;
                }
            }
        }
    }

    let root = std::env::temp_dir().join("sumimi-order-cost");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;

    match &source {
        Some(path) => {
            // **The rows that were imported** — read out of the cold tier.
            let conn = Connection::open_in_memory()?;
            let rows: i64 = conn.query_row(
                &format!("SELECT count(*) FROM read_parquet('{path}')"),
                [],
                |row| row.get(0),
            )?;
            println!("rows          {rows}");
            println!("ids           {}", if random { "random" } else { "as they are" });
            println!();
            let rows_sql = format!("read_parquet('{path}')");
            let from = if burst_mode {
                burst(&rows_sql)
            } else {
                rows_with_ids(&rows_sql, random)
            };
            if burst_mode {
                println!("burst         the rows re-timed, the ids given again");
            }
            measure(&conn, &from, rows, &root)?;

        }
        None => {
            // **Our own rows** — the product's write path, into a site of its own.
            let directory = std::env::temp_dir().join("sumimi-order-cost-src");
            let _ = std::fs::remove_dir_all(&directory);
            std::fs::create_dir_all(&directory)?;
            let db = sumimi::service::pool::Db::open(&directory.join("data.duckdb"), "1GB")?;
            let site = db.create_website("Example", Some("example.com"), 0, None,sumimi::service::db::NO_ORG)?.id;
            for batch in hits(&site, count).chunks(1_000) {
                db.write_batch(batch)?;
            }
            let alias = sumimi::service::db::site_alias(&site);
            db.with_read(|conn| {
                let rows: i64 = conn.query_row(
                    &format!("SELECT count(*) FROM {alias}.website_event"),
                    [],
                    |row| row.get(0),
                )?;
                println!("rows          {rows}");
                println!();
                measure(conn, &format!("{alias}.website_event"), rows, &root)
            })?;

            // ------------------------------------------------------------------
            // ClickHouse — the same rows, its own order (part of the table)
            // ------------------------------------------------------------------
            let url = std::env::var("SUMIMI_TEST_CLICKHOUSE")
                .unwrap_or_else(|_| "http://127.0.0.1:8123".to_string());
            let ch_directory = std::env::temp_dir().join("sumimi-order-cost-ch");
            let _ = std::fs::remove_dir_all(&ch_directory);
            std::fs::create_dir_all(&ch_directory)?;
            let ch = sumimi::service::clickhouse::ClickHouseBackend::connect(
                &url,
                "sumimi_order_cost",
                &ch_directory,
                None,
                None,
            )?;
            ch.reset()?;
            let site = ch.create_website("Example", Some("example.com"), 0, None,sumimi::service::db::NO_ORG)?.id;
            let mut rows = hits(&site, count);
            for hit in rows.iter_mut() {
                hit.website_id = site.clone();
            }
            let started = Instant::now();
            for batch in rows.chunks(1_000) {
                ch.write_batch(batch)?;
            }
            let size = ch.stats()?.size_bytes as u64;
            println!();
            println!(
                "clickhouse                    {size:>14} {:>9.1} {:>9.1} s",
                size as f64 / rows.len() as f64,
                started.elapsed().as_secs_f64()
            );
        }
    }
    Ok(())
}
