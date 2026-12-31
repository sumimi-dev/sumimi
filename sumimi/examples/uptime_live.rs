//! **The uptime's checks, written the way the product writes them.**
//!
//! The comparison in `uptime_types` measured a table that was **built in one
//! go** — a `COPY` of a million rows. That is not what the product does: the
//! checker asks every target once an interval and hands the round's checks
//! over as a small batch, over and over, for as long as the instance runs.
//!
//! ⇒ ⇒ So this measures the thing that is actually in the product:
//!
//! - **the incremental append** — one small batch every round, in the
//!   product's own code path (`Storage::write_uptime_checks`);
//! - **the file that comes out of it** — the bytes, and the bytes per check;
//! - **the panel's read** — the last ten thousand checks of one target, and
//!   the whole target.
//!
//! The old shape is the control plane's SQLite, and its numbers are the ones
//! measured before (174.9 B a row, 91.9 MB a target a year) — this example
//! does not rebuild them, it measures the new side.
//!
//! ```bash
//! cargo run --release --example uptime_live -p sumimi-service -- <a directory> [rounds] [targets]
//! ```


/// **The org the checks belong to** — the example's own.
const ORG: &str = "example-org";

use std::time::Instant;

use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;
use sumimi::service::uptime::UptimeCheck;

/// **How often the checker asks** — five minutes, the product's default.
const INTERVAL_SECS: i64 = 300;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory to write into");
    let rounds: u64 = args.next().map(|v| v.parse().expect("rounds")).unwrap_or(10_000);
    let targets: usize = args.next().map(|v| v.parse().expect("targets")).unwrap_or(8);

    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join("live.duckdb");
    let _ = std::fs::remove_file(&path);

    let db = Db::open(&path, "256MB")?;
    let now = sumimi::service::db::now();

    // **The targets** — the ids are the ones the control plane hands out.
    let ids: Vec<String> = (0..targets).map(|index| format!("target-{index:04}")).collect();

    println!("rounds              {rounds} (one every {INTERVAL_SECS} s)");
    println!("targets             {targets}");
    println!(
        "checks              {} ({} a target a year at {} rounds a day)",
        rounds * targets as u64,
        rounds * targets as u64 / targets as u64,
        86_400 / INTERVAL_SECS
    );

    // **The writes** — one batch a round, the way the checker does it.
    let started = Instant::now();
    let mut times: Vec<f64> = Vec::with_capacity(rounds as usize);
    for round in 0..rounds {
        let at = now + chrono::Duration::seconds((round as i64) * INTERVAL_SECS);
        let batch: Vec<UptimeCheck> = ids
            .iter()
            .enumerate()
            .map(|(index, id)| {
                // **The shape of a real check** — mostly a small number, with
                // the slow ones and the failures mixed in.
                let slow = (round + index as u64) % 97 == 0;
                let down = (round + index as u64) % 211 == 0;
                UptimeCheck {
                    status: if down {
                        sumimi::service::uptime::STATUS_DOWN
                    } else {
                        sumimi::service::uptime::STATUS_UP
                    },
                    http_code: if down { Some(503) } else { Some(200) },
                    latency_ms: Some(if slow { 8_000 + index as u64 * 37 } else { 90 + index as u64 }),
                    error: if down { Some("the server answered with 503".to_string()) } else { None },
                    network_ok: None,
                    ..UptimeCheck::new(
                        id,
                        Some(format!("https://host-{index}.example.com/health")),
                        at,
                        ORG,
                    )
                }
            })
            .collect();
        let round_started = Instant::now();
        db.write_uptime_checks(&batch)?;
        times.push(round_started.elapsed().as_secs_f64() * 1000.0);
    }
    let write = started.elapsed();

    // **The file** — what came out of it. DuckDB keeps the newest writes in
    // the write-ahead log, so the file is measured **after a checkpoint** —
    // the bytes on the disk are what the instance's backup would copy.
    db.with_connection(|conn| {
        conn.execute_batch("CHECKPOINT")?;
        Ok(())
    })?;
    let (bytes, used) = sumimi::service::db::file_bytes(&path)?;
    let wal = std::fs::metadata(dir.join("live.duckdb.wal")).map(|m| m.len()).unwrap_or(0);
    let rows = rounds * targets as u64;
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    println!();
    println!("write               {:.3} s for {rows} checks", write.as_secs_f64());
    println!("  a round           {:.3} ms (median of {})", times[times.len() / 2], times.len());
    println!("  the slowest       {:.3} ms", times[times.len() - 1]);
    println!(
        "file                {bytes} B on the disk, {used} B of data ({:.2} B a check) — the log {wal} B",
        used as f64 / rows as f64
    );
    // **A target's year** — 288 rounds a day, 365 days.
    let per_year = 86_400 / INTERVAL_SECS * 365;
    println!(
        "  a target a year   {:.2} MB ({per_year} checks)",
        used as f64 / rows as f64 * per_year as f64 / 1_000_000.0
    );

    // **The reads** — the panel's two.
    let target = &ids[0];
    for (label, limit) in [("the last 10,000", 10_000i64), ("the whole target", 1_000_000)] {
        let mut times = Vec::new();
        let mut out = 0usize;
        for _ in 0..5 {
            let started = Instant::now();
            let checks = db.uptime_checks(ORG, target, 0, limit)?;
            times.push(started.elapsed().as_secs_f64() * 1000.0);
            out = checks.len();
        }
        times.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!("{label:<20} {:>8.1} ms (median of 5) — {out} rows", times[2]);
    }

    // **The compaction** — the product's own answer to a file that grew in
    // small pieces: the tables are written into a new file and the new file
    // is swapped in. **The rows of the uptime are in the main file**, so they
    // go with it.
    drop(db);
    let conn = duckdb::Connection::open(&path)?;
    let started = Instant::now();
    sumimi::service::db::compact_to_new_file(&path, &conn)?;
    drop(conn);
    sumimi::service::db::swap_in_compacted(&path)?;
    let (compacted, compacted_used) = sumimi::service::db::file_bytes(&path)?;
    println!(
        "compacted           {:.3} s — {compacted} B on the disk, {compacted_used} B of data ({:.2} B a check)",
        started.elapsed().as_secs_f64(),
        compacted_used as f64 / rows as f64
    );
    println!(
        "  a target a year   {:.2} MB",
        compacted_used as f64 / rows as f64 * per_year as f64 / 1_000_000.0
    );

    Ok(())
}
