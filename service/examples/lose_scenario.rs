//! **输的那一行** —— 我们的 DuckDB + Parquet 冷层 对 我们的 ClickHouse。
//!
//! **这一份量的是 `full` 档** —— **每一列都填满**（原始地址 · 原始 agent · 五项 vitals
//! 都在）⇒ ⇒ **它的数是记分牌那一档（`default` 档 · 地址与 agent 哈希 · vitals 关）的
//! 两倍** ⇒ ⇒ **两边的数不可互比** ⇒ ⇒ 记分牌那一档的同一个量在私有仓
//! （`sumimi-pro` 的 `lose_scenario` 例程 · `SUMIMI_PRIVACY=default`）。
//!
//! 同一批数据（[`sumimi_service::testing::dataset`] 造的那批：三个站 · 45 天 · 一百万
//! 次访问），两个引擎，一样的口径：
//!
//! 1. **我们的 DuckDB**：写进去 ⇒ ⇒ 封口（老的进 Parquet 分片）⇒ ⇒ 并片 ⇒ ⇒
//!    **热库那一份**与**冷层那一份**分开量 ⇒ ⇒ 合计；
//! 2. **分片的顺序**：今天的（`created_at`）对 [D-079](https://github.com/sumimi-dev/mneme/blob/main/DECISIONS.md)
//!    那个形状（`日, visit_id, event_id`）⇒ ⇒ **再对 ClickHouse 自己的键**（同一个写器，
//!    只差键）⇒ ⇒ 同一批行，各写一遍 ⇒ ⇒ **键的影响与格式的影响分开**；
//! 3. **我们的 ClickHouse**：同一批行进它的表 ⇒ ⇒ 它那份 part 多少字节。
//!
//! **逐列**（Parquet 的 `parquet_metadata` 对 ClickHouse 的 `system.parts_columns`）
//! ⇒ ⇒ 每一列的字节摆在一起 ⇒ ⇒ 差在哪一列上一眼看得见。
//!
//! ```bash
//! cargo run --release --example lose_scenario -p sumimi-service -- 1000000
//! ```

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use sumimi_service::pool::Db;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};

/// **The days that are still hot** — the same two the archive uses.
const GRACE_DAYS: i64 = 2;

/// **The orders under test** — today's, the one D-079 asks for, and the key
/// ClickHouse's own table has.
///
/// **The third one is written with our writer** ⇒ ⇒ the format is the same and
/// only the key differs ⇒ ⇒ what it costs is the key's, not the format's.
const ORDERS: &[(&str, &str)] = &[
    ("the new key (D-079)", "date_trunc('day', created_at), visit_id, event_id"),
    (
        "the key of clickhouse",
        "website_id, date_trunc('day', created_at), \
         ifNull(session_start, TIMESTAMP '1970-01-01'), visit_id",
    ),
];

/// **The bytes of a directory, and of everything under it.**
fn tree(path: &Path) -> u64 {
    if path.is_file() {
        return std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    let mut total = 0;
    let mut stack = vec![path.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                total += std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            }
        }
    }
    total
}

/// **The shards of the cold tier** — the Parquet files.
fn shards(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "parquet") {
                out.push(path);
            }
        }
    }
    out.sort();
    out
}

/// **The bytes of every column, in a set of Parquet files.**
fn parquet_columns(conn: &duckdb::Connection, glob: &str) -> anyhow::Result<Vec<(String, u64)>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT path_in_schema, CAST(sum(total_compressed_size) AS BIGINT) AS bytes \
         FROM parquet_metadata([{glob}]) GROUP BY 1"
    ))?;
    let mut rows = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        out.push((row.get(0)?, row.get::<_, i64>(1)? as u64));
    }
    Ok(out)
}

/// **The bytes of every column, in ClickHouse's parts.**
///
/// **The columns' data only** — the marks and the primary index are not in
/// there ⇒ ⇒ the sum is a little less than the part's size.
fn clickhouse_columns(url: &str, database: &str) -> anyhow::Result<Vec<(String, u64)>> {
    let sql = format!(
        "SELECT column, sum(column_data_compressed_bytes) \
         FROM system.parts_columns \
         WHERE database = '{database}' AND table = 'website_event' AND active \
         GROUP BY column"
    );
    let request = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent()
        .post(&format!("{url}/?database={database}"))
        .header("Content-Type", "text/plain; charset=utf-8");
    let mut answer = request.send(format!("{sql}\nFORMAT TSV"))?;
    let status = answer.status().as_u16();
    let text = answer.body_mut().read_to_string()?;
    if !(200..300).contains(&status) {
        anyhow::bail!("ClickHouse said: {}", text.trim());
    }
    let mut out = Vec::new();
    for line in text.lines() {
        let mut parts = line.split('\t');
        if let (Some(name), Some(bytes)) = (parts.next(), parts.next()) {
            out.push((name.to_string(), bytes.parse().unwrap_or(0)));
        }
    }
    Ok(out)
}

/// **访问成串** — the design's own measure: how many visits sit in one piece.
fn visits_together(conn: &duckdb::Connection, source: &str) -> anyhow::Result<(i64, i64)> {
    Ok(conn.query_row(
        &format!(
            "WITH rows AS (SELECT visit_id, row_number() OVER () AS n FROM {source}), \
             span AS (SELECT visit_id, count(*) AS c, max(n) - min(n) + 1 AS s FROM rows GROUP BY visit_id) \
             SELECT sum(CASE WHEN s = c THEN 1 ELSE 0 END), count(*) FROM span"
        ),
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

fn main() -> anyhow::Result<()> {
    let visits: i64 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000);

    let root = std::env::temp_dir().join("sumimi-lose-scenario");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root)?;

    // ------------------------------------------------------------------
    // The data — the same builder the scoreboard used
    // ------------------------------------------------------------------
    let path = root.join("data.duckdb");
    let db = Db::open(&path, "4GB")?;
    let mut ids = Vec::new();
    for (name, domain) in sumimi_service::testing::SITES.iter() {
        let id = db.create_website(name, Some(domain), 0, None,sumimi_service::db::NO_ORG)?.id;
        ids.push(id);
    }
    let dataset = sumimi_service::testing::dataset::build(
        sumimi_service::testing::dataset::visitors_per_day_for(visits),
        &ids,
    );
    let rows = dataset.hits.len() as i64;
    println!("visits         {visits}");
    println!("rows           {rows}");
    println!();

    // ------------------------------------------------------------------
    // Ours, on DuckDB — the hot tier first
    // ------------------------------------------------------------------
    let started = Instant::now();
    for chunk in dataset.hits.chunks(5_000) {
        db.write_batch(chunk)?;
    }
    let write = started.elapsed();
    println!("=== our duckdb ===");
    println!("write          {:.1} s", write.as_secs_f64());

    // **The archive** — the days that are due are sealed into Parquet, the hot
    // rows go, and the parts are merged.
    let started = Instant::now();
    let sealed = db.seal_cold(GRACE_DAYS)?;
    for (site, day) in &sealed.days {
        db.finish_cold(site, *day, &sealed.shards)?;
    }
    db.merge_cold(GRACE_DAYS)?;
    let archive = started.elapsed();
    // **The shards live in the orgs' trees** — the layout moved them there
    // (schema v19) — so every root is walked, not just the instance's.
    let cold_roots = db.cold().roots();
    let cold: u64 = cold_roots.iter().map(|root| tree(root)).sum();
    println!("archive        {:.1} s", archive.as_secs_f64());
    println!("cold tier      {cold} B   ({:.1} B/row)", cold as f64 / rows as f64);

    // ------------------------------------------------------------------
    // The shards' order — today's against D-079's shape and against the key
    // ClickHouse's own table has
    // ------------------------------------------------------------------
    let mut files: Vec<PathBuf> = Vec::new();
    for root in &cold_roots {
        files.extend(shards(root));
    }
    files.sort();
    println!();
    println!("shards         {} files", files.len());
    let mut bytes = 0u64;
    for file in &files {
        bytes += std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    }
    println!("their bytes    {bytes} B   ({:.1} B/row)", bytes as f64 / rows as f64);

    // **The rows of the shards** — read them back and write them again in the
    // other orders.
    let columns = sumimi_service::schema::EVENT
        .iter()
        .map(|column| column.name)
        .collect::<Vec<_>>()
        .join(", ");
    let field_ids = sumimi_service::schema::EVENT
        .iter()
        .enumerate()
        .map(|(index, column)| format!("\"{}\": {}", column.name, index + 1))
        .collect::<Vec<_>>()
        .join(", ");
    let mut together_today = 0i64;
    let mut visits_all = 0i64;
    let mut rewritten_bytes: Vec<u64> = vec![0; ORDERS.len()];
    let mut rewritten_together: Vec<i64> = vec![0; ORDERS.len()];
    for (index, file) in files.iter().enumerate() {
        let path = file.to_string_lossy().replace('\'', "''");
        let source = format!("read_parquet('{path}')");
        for (order, (_, clause)) in ORDERS.iter().enumerate() {
            let dir = root.join(format!("order-{order}"));
            std::fs::create_dir_all(&dir)?;
            let out = dir.join(format!("{index}.parquet"));
            db.with_read(|conn| {
                conn.execute_batch(&format!(
                    "COPY (SELECT {columns} FROM {source} ORDER BY {clause}) \
                     TO '{out}' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {{{field_ids}}})",
                    out = out.to_string_lossy().replace('\'', "''"),
                ))?;
                Ok(())
            })?;
            rewritten_bytes[order] += std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);
        }

        // **访问成串** — the design's own measure, for today's order and for the
        // two others.
        db.with_read(|conn| {
            let (today, all) = visits_together(conn, &source)?;
            together_today += today;
            visits_all += all;
            for (order, _) in ORDERS.iter().enumerate() {
                let file = root.join(format!("order-{order}")).join(format!("{index}.parquet"));
                let (new, _) = visits_together(
                    conn,
                    &format!("read_parquet('{}')", file.to_string_lossy().replace('\'', "''")),
                )?;
                rewritten_together[order] += new;
            }
            Ok(())
        })?;
    }
    println!(
        "访问成串        today {:.1}%",
        100.0 * together_today as f64 / visits_all.max(1) as f64
    );
    for (order, (name, _)) in ORDERS.iter().enumerate() {
        println!(
            "              {name:<22} {:.1} B/row   ({:.1}% smaller)   访问成串 {:.1}%",
            rewritten_bytes[order] as f64 / rows as f64,
            100.0 * (1.0 - rewritten_bytes[order] as f64 / bytes as f64),
            100.0 * rewritten_together[order] as f64 / visits_all.max(1) as f64
        );
    }

    // ------------------------------------------------------------------
    // Ours, on ClickHouse — the same rows
    // ------------------------------------------------------------------
    let url = std::env::var("SUMIMI_TEST_CLICKHOUSE")
        .unwrap_or_else(|_| "http://127.0.0.1:8123".to_string());
    let ch_directory = root.join("ch");
    std::fs::create_dir_all(&ch_directory)?;
    let ch = sumimi_service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_lose_scenario",
        &ch_directory,
        None,
        None,
    )?;
    ch.reset()?;
    let mut hits = dataset.hits.clone();
    for (index, hit) in hits.iter_mut().enumerate() {
        hit.website_id = ids[index % ids.len()].clone();
    }
    let started = Instant::now();
    for chunk in hits.chunks(5_000) {
        ch.write_batch(chunk)?;
    }
    let size = ch.stats()?.size_bytes as u64;
    println!();
    println!("=== our clickhouse ===");
    println!("write          {:.1} s", started.elapsed().as_secs_f64());
    println!(
        "clickhouse     {size} B   ({:.1} B/row)",
        size as f64 / rows as f64
    );

    // ------------------------------------------------------------------
    // Column by column — ours (every order) against ClickHouse's
    // ------------------------------------------------------------------
    // **The shards live in the orgs' trees** — the layout moved them there
    // (schema v19) — so every root is walked, not just the instance's.
    let cold_roots = db.cold().roots();
    let shard_glob = cold_roots
        .iter()
        .map(|root| format!("{}/**/*.parquet", root.to_string_lossy()))
        .collect::<Vec<String>>()
        .join(", ");
    let (today_columns, order_columns, theirs) = db.with_read(|conn| {
        let today = parquet_columns(conn, &shard_glob)?;
        let orders = ORDERS
            .iter()
            .enumerate()
            .map(|(order, _)| {
                let glob = format!("{}/order-{order}/*.parquet", root.to_string_lossy());
                parquet_columns(conn, &glob)
            })
            .collect::<anyhow::Result<Vec<_>>>()?;
        Ok((today, orders, clickhouse_columns(&url, "sumimi_lose_scenario")?))
    })?;
    let theirs: BTreeMap<String, u64> = theirs.into_iter().collect();
    let today_columns: BTreeMap<String, u64> = today_columns.into_iter().collect();
    let order_columns: Vec<BTreeMap<String, u64>> = order_columns
        .into_iter()
        .map(|columns| columns.into_iter().collect())
        .collect();

    println!();
    println!("=== every column (bytes a row) ===");
    let mut header = format!("{:<20} {:>10}", "column", "our shards");
    for (name, _) in ORDERS.iter() {
        header.push_str(&format!(" {name:>22}"));
    }
    header.push_str(&format!(" {:>12} {:>10}", "clickhouse", "we - ch"));
    println!("{header}");
    let mut names: Vec<&String> = today_columns.keys().collect();
    for map in &order_columns {
        for name in map.keys() {
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    for name in theirs.keys() {
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort_by_key(|name| {
        std::cmp::Reverse(std::cmp::max(
            today_columns.get(*name).copied().unwrap_or(0),
            theirs.get(*name).copied().unwrap_or(0),
        ))
    });
    let mut sums = vec![0u64; ORDERS.len()];
    let mut sum_today = 0u64;
    let mut sum_theirs = 0u64;
    for name in &names {
        let a = today_columns.get(*name).copied().unwrap_or(0) as f64 / rows as f64;
        let c = theirs.get(*name).copied().unwrap_or(0) as f64 / rows as f64;
        let mut line = format!("{name:<20} {a:>10.2}");
        let mut empty = a < 0.05 && c < 0.05;
        for (order, map) in order_columns.iter().enumerate() {
            let b = map.get(*name).copied().unwrap_or(0) as f64 / rows as f64;
            sums[order] += map.get(*name).copied().unwrap_or(0);
            if b >= 0.05 {
                empty = false;
            }
            line.push_str(&format!(" {b:>22.2}"));
        }
        sum_today += today_columns.get(*name).copied().unwrap_or(0);
        sum_theirs += theirs.get(*name).copied().unwrap_or(0);
        if empty {
            continue;
        }
        line.push_str(&format!(" {c:>12.2} {:>10.2}", a - c));
        println!("{line}");
    }
    let mut footer = format!("{:<20} {:>10.2}", "the columns", sum_today as f64 / rows as f64);
    for sum in &sums {
        footer.push_str(&format!(" {:>22.2}", *sum as f64 / rows as f64));
    }
    footer.push_str(&format!(
        " {:>12.2} {:>10.2}",
        sum_theirs as f64 / rows as f64,
        (sum_today as f64 - sum_theirs as f64) / rows as f64
    ));
    println!("{footer}");

    // **The reports answer** — the same numbers, from the hot tier and the cold.
    let window = &dataset.windows[0];
    let query = ReportQuery::new(
        &window.website_id,
        TimeRange {
            start: window.range.start,
            end: window.range.end,
        },
    );
    let summary = db.summary(&query)?;
    println!();
    println!(
        "the report     {} page views / {} visitors / {} views",
        summary.pageviews, summary.visitors, summary.views
    );

    // ------------------------------------------------------------------
    // The instance on the disk — **the database closed**
    //
    // **A closed database gives its dead space back** ⇒ ⇒ the number is the
    // one the scoreboard's tool prints (it measures after `drop(db)`) ⇒ ⇒
    // the two are comparable.
    // ------------------------------------------------------------------
    drop(db);
    let hot_after = tree(&path) + tree(&sumimi_service::db::sites_dir(&path));
    let total = hot_after + cold;
    println!();
    println!("=== on the disk (the database closed) ===");
    println!("hot after      {hot_after} B   ({:.1} B/row)", hot_after as f64 / rows as f64);
    println!(
        "duckdb + cold  {total} B   ({:.1} B/row)   ← the row that loses",
        total as f64 / rows as f64
    );
    Ok(())
}
