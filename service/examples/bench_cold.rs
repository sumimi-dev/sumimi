//! **热层与 Parquet 冷层，各占多少** —— 同一批数据。
//!
//! DuckDB 的冷层是 **Parquet 文件** ✓ ⇒ ⇒ 那是它跟别家的一个真差别：数据落成
//! 什么格式，是可以自己选的还是只能认引擎的。
//!
//! 这个程序量三件事：
//!
//! 1. 同一批行走完热层，占多少；
//! 2. **同样的行走完封口（落进冷层的 Parquet 分片），占多少**；
//! 3. 同一批行走进 clickhouse，占多少 —— 以及**它的 part 是不是 Parquet**。
//!
//! ```bash
//! cargo run --release --example bench_cold -p sumimi-service -- 1000000
//! ```

use std::time::Instant;

use sumimi_service::models::Hit;
use sumimi_service::storage::{ReportQuery, Storage, TimeRange};

/// **The hits** — `count` of them, spread over ninety days.
fn hits(site: &str, count: i64) -> Vec<Hit> {
    let start = chrono::DateTime::from_timestamp(1_700_000_000, 0)
        .map(|d| d.naive_utc())
        .unwrap();
    (0..count)
        .map(|index| {
            let session = index / 3;
            let visitor = index / 9;
            sumimi_service::testing::HitBuilder::new(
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

/// **The bytes of a directory, and of everything under it.**
fn tree(path: &std::path::Path) -> u64 {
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

fn main() -> anyhow::Result<()> {
    let count: i64 = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1_000_000);

    // ------------------------------------------------------------------
    // DuckDB: the hot tier, then the cold tier
    // ------------------------------------------------------------------
    let directory = std::env::temp_dir().join("sumimi-bench-cold");
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("data.duckdb");
    let db = sumimi_service::pool::Db::open(&path, "256MB")?;
    let site = db.create_website("Example", Some("example.com"), 0, None,sumimi_service::db::NO_ORG)?.id;

    let rows = hits(&site, count);
    let started = Instant::now();
    for batch in rows.chunks(1_000) {
        db.write_batch(batch)?;
    }
    let write = started.elapsed();

    let hot = tree(&directory);
    println!("=== duckdb ===");
    println!("写 {count} 行           {:.3} s", write.as_secs_f64());
    println!("热层（.duckdb 文件）    {hot} B   ({:.1} B/行)", hot as f64 / count as f64);

    // **The seal** —— the old rows become shards (Parquet), then the hot rows go.
    db.with_read(|conn| {
        let ids = sumimi_service::db::site_ids(conn)?;
        println!("站：{ids:?}");
        for id in &ids {
            let alias = sumimi_service::db::site_alias(id);
            let earliest: Option<chrono::NaiveDateTime> = conn.query_row(
                &format!("SELECT min(created_at) FROM {alias}.website_event"),
                [],
                |row| row.get(0),
            )?;
            let n: i64 = conn.query_row(
                &format!("SELECT count(*) FROM {alias}.website_event"),
                [],
                |row| row.get(0),
            )?;
            println!("  {alias}: 最早 {earliest:?}，{n} 行");
        }
        Ok(())
    })?;
    let sealed = db.seal_cold(0)?;
    for (site, day) in &sealed.days {
        let shards: Vec<sumimi_service::cold::Shard> = sealed
            .shards
            .iter()
            .filter(|shard| shard.site == *site)
            .cloned()
            .collect();
        db.finish_cold(site, *day, &shards)?;
    }
    let cold = tree(db.cold().root());
    let hot_after = tree(&directory);
    println!("封口之后的冷层          {cold} B   ({:.1} B/行)", cold as f64 / count as f64);
    println!("封口之后的整个实例      {hot_after} B   ({:.1} B/行)", hot_after as f64 / count as f64);
    println!("冷层里的文件            {:?}", shards_of(db.cold().root()));

    // **The reports still answer** —— the hot rows are gone, the shards are there.
    let query = ReportQuery::new(
        &site,
        TimeRange {
            start: chrono::DateTime::from_timestamp(0, 0)
                .map(|d| d.naive_utc())
                .unwrap(),
            end: chrono::DateTime::from_timestamp(2_000_000_000, 0)
                .map(|d| d.naive_utc())
                .unwrap(),
        },
    );
    let summary = db.summary(&query)?;
    println!(
        "封口之后的汇总          {} 页 / {} 访客 / {} 会话",
        summary.pageviews, summary.visitors, summary.views
    );

    // ------------------------------------------------------------------
    // ClickHouse: the same rows, and what format they are in
    // ------------------------------------------------------------------
    let url = std::env::var("SUMIMI_TEST_CLICKHOUSE")
        .unwrap_or_else(|_| "http://127.0.0.1:8123".to_string());
    let ch_directory = std::env::temp_dir().join("sumimi-bench-cold-ch");
    let _ = std::fs::remove_dir_all(&ch_directory);
    std::fs::create_dir_all(&ch_directory)?;
    let ch = sumimi_service::clickhouse::ClickHouseBackend::connect(
        &url,
        "sumimi_bench_cold",
        &ch_directory,
        None,
        None,
    )?;
    ch.reset()?;
    let ch_site = ch.create_website("Example", Some("example.com"), 0, None,sumimi_service::db::NO_ORG)?.id;
    let rows = hits(&ch_site, count);
    let started = Instant::now();
    for batch in rows.chunks(1_000) {
        ch.write_batch(batch)?;
    }
    println!("\n=== clickhouse ===");
    println!("写 {count} 行           {:.3} s", started.elapsed().as_secs_f64());
    println!(
        "它的 part               {} B   ({:.1} B/行)",
        ch.stats()?.size_bytes,
        ch.stats()?.size_bytes as f64 / count as f64
    );

    // **Is a part a Parquet file?** — ask the server where the parts are, then
    // ask DuckDB to read one.
    let parts = part_paths(&url, "sumimi_bench_cold")?;
    for part in parts.iter().take(1) {
        println!("part 的路径             {part}");
        let files = std::fs::read_dir(part).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>();
        println!("part 里的文件           {:?}", files.iter().map(|p| p.file_name().unwrap().to_string_lossy().to_string()).collect::<Vec<_>>());
        for file in files.iter().take(2) {
            let readable = dudb_reads(&file.to_string_lossy());
            println!("  duckdb 的 read_parquet 能读 {} 吗  {readable}", file.file_name().unwrap().to_string_lossy());
        }
    }
    Ok(())
}

/// **The shards in the cold tier** —— their names say what they are.
fn shards_of(root: &std::path::Path) -> Vec<String> {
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
                out.push(path.file_name().unwrap().to_string_lossy().to_string());
            }
        }
    }
    out.sort();
    out.truncate(3);
    out
}

/// **Where clickhouse keeps its parts.**
fn part_paths(url: &str, database: &str) -> anyhow::Result<Vec<String>> {
    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent();
    let answer = agent
        .post(&format!("{}/?database={database}", url.trim_end_matches('/')))
        .header("Content-Type", "text/plain; charset=utf-8")
        .send(
            "SELECT path FROM system.parts WHERE active AND database = currentDatabase() \
             ORDER BY path LIMIT 3 FORMAT TSV",
        )?;
    let text = answer
        .into_body()
        .read_to_string()
        .unwrap_or_default();
    Ok(text.lines().map(|line| line.to_string()).collect())
}

/// **Can DuckDB read a clickhouse part as Parquet?**
fn dudb_reads(part: &str) -> String {
    // The file is not Parquet — the answer is duckdb's own error.
    let path = part.replace('\'', "''");
    match std::process::Command::new("dudb")
        .arg("sql")
        .arg(format!(
            "SELECT count(*) FROM read_parquet('{path}') LIMIT 1"
        ))
        .output()
    {
        Ok(output) => {
            let text = String::from_utf8_lossy(&output.stderr).to_string();
            if output.status.success() {
                "能（！）".to_string()
            } else {
                let first = text.lines().find(|line| line.contains("Error")).unwrap_or("不能");
                format!("不能 —— {first}")
            }
        }
        Err(_) => "没试（没有 dudb）".to_string(),
    }
}
