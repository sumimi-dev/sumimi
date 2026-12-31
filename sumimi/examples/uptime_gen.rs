//! The uptime's checks, **as they really look** — a generator for the cold
//! tier's measurement.
//!
//! The shape is the one the product has today (`uptime.rs`): a target, a URL,
//! the moment the check ran, whether it answered, the status, the latency, the
//! error text and whether our own network was the problem. There is no id:
//! the `id` in the control plane's SQLite is the rowid, not data.
//!
//! Three things make the rows real, and all three change the bytes:
//!
//! - **the check runs when it runs** — the schedule is every minute, but the
//!   jitter is the network, the queue, the machine being busy;
//! - **the latency is a slow-moving thing** — adjacent checks are *similar*,
//!   because the target's own slowness drifts and does not jump. A generator
//!   that draws every check independently measures a fiction, and the fiction
//!   flatters one encoding more than another;
//! - **the network goes down** — for a while, for everyone, and then it comes
//!   back with a jump: the checks right after the outage are slow, not normal.
//!
//! The latency is capped at 65 535 ms (65 s), the bound the type comparison
//! (int16 / int32 / int64) is measured on. The generator prints how many rows
//! the cap actually clips, so the cost of that bound is visible rather than
//! assumed.
//!
//! It writes the same rows three ways, so the bytes can be compared without
//! changing the data:
//!
//! - `uptime_v1.parquet` — the engine's default (the format version 1);
//! - `uptime_v2.parquet` — the same rows with `PARQUET_VERSION 'v2'`, which
//!   lets the writer use the delta encodings;
//! - `uptime.duckdb` — the hot layer's shape, for the read side.
//!
//! ```bash
//! cargo run --release --example uptime_gen -p sumimi-service -- <a directory> [targets] [days] [seed]
//! ```

use anyhow::Result;
use duckdb::Connection;
use std::io::Write;

/// **The scheduler's interval** — the uptime checks a target every minute.
const INTERVAL_SECS: i64 = 60;

/// **The bound the latency is measured on** — 65 535 ms is 65 s, and it is
/// also the largest value a 16-bit signed integer holds.
const MAX_LATENCY_MS: i64 = 65_535;

/// A target: an id, the address that is asked, and the day it stops being
/// asked (a target that is decommissioned mid-window is ordinary).
struct Target {
    id: String,
    url: String,
    until_day: i64,
}

/// **A target's live behaviour** — its own usual latency, where it is right
/// now, and the slow period it is in. The baseline *drifts*; it is not
/// redrawn every check.
struct TargetLive {
    /// **Where the baseline is now.**
    base: f64,
    /// **The target's own usual latency** — the baseline comes back to it,
    /// so it wanders around a place instead of walking off to a corner.
    usual: f64,
    slow_left: u32,
    slow_factor: f64,
}

/// **Our own network** — it goes down for a while, for everyone, and comes
/// back with a ramp.
struct Network {
    outage_left: u32,
    recovery_left: u32,
    next_start: u64,
}

/// **A deterministic generator** — the same seed gives the same rows, so a
/// measurement can be repeated.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }

    /// **A number in `0..1`** — the drift and the noise come from here.
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// **When the check actually ran** — the schedule is the minute, but the
/// check runs when it runs: the queue, the machine being busy.
fn schedule_jitter(rng: &mut Rng) -> i64 {
    match rng.below(1000) {
        0..=799 => rng.below(1_000) as i64,
        800..=949 => 1_000 + rng.below(4_000) as i64,
        _ => 5_000 + rng.below(55_000) as i64,
    }
}

/// **The drift of a target's baseline** — slow, mean-reverting, and the reason
/// two adjacent checks look alike.
fn drift(state: &mut TargetLive, rng: &mut Rng) {
    let pull = (state.usual - state.base) * 0.1;
    let noise = (rng.unit() - 0.5) * state.usual * 0.25;
    state.base = (state.base + pull + noise).clamp(5.0, 5_000.0);
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let dir = args.next().expect("a directory to write into");
    let targets_count: i64 = args.next().map(|v| v.parse().expect("targets")).unwrap_or(8);
    let days: i64 = args.next().map(|v| v.parse().expect("days")).unwrap_or(90);
    let seed: u64 = args.next().map(|v| v.parse().expect("seed")).unwrap_or(20_260_121_015);
    // **The control** — `flat` draws every check independently: the same
    // data, without the correlation. It is the ruler for "how much of the
    // compression is the correlation".
    let flat: bool = args.next().map(|v| v == "flat").unwrap_or(false);
    // **The product's shape** — `sec` truncates the moment to the second:
    // that is what the hot layer keeps (`ts()` is `timestamp()`), so the
    // sub-second jitter never reaches the cold tier.
    let seconds: bool = args.next().map(|v| v == "sec").unwrap_or(false);

    let dir = std::path::PathBuf::from(dir);
    std::fs::create_dir_all(&dir)?;

    let mut rng = Rng(seed);
    let mut targets = Vec::new();
    for index in 0..targets_count {
        targets.push(Target {
            id: format!("{:016x}-{:04x}-4{:03x}-8{:03x}-{:012x}", rng.next(), rng.below(0x10000), rng.below(0x1000), rng.below(0x1000), rng.next()),
            url: format!("https://{}.example.com/health", ["cn", "www", "api", "hub", "shop", "docs", "status", "app"][index as usize % 8]),
            // **One target is decommissioned** two thirds of the way in.
            until_day: if index == 0 { days * 2 / 3 } else { days },
        });
    }
    let mut live: Vec<TargetLive> = Vec::with_capacity(targets.len());
    for _ in &targets {
        // **Each target has its own usual latency** — a small site answers in
        // 40 ms, a big one in 600.
        let usual = 30.0 + rng.below(770) as f64;
        live.push(TargetLive { base: usual, usual, slow_left: 0, slow_factor: 1.0 });
    }
    let mut network = Network { outage_left: 0, recovery_left: 0, next_start: 1_000 };

    // **The rows, in the order they were written** — the checks run on a
    // schedule, so the file is in time order.
    let csv = dir.join("uptime.csv");
    let mut file = std::fs::File::create(&csv)?;
    writeln!(file, "target_id,url,at_us,ok,status,latency_ms,error,network_ok")?;
    let mut rows: u64 = 0;
    let mut failures: u64 = 0;
    let mut timeouts: u64 = 0;
    let mut outages: u64 = 0;
    let mut clipped: u64 = 0;
    let mut raw_max: i64 = 0;
    let start = chrono::DateTime::from_timestamp(1_767_225_600, 0).expect("a start");
    for day in 0..days {
        for minute in 0..(24 * 60) {
            let tick = (day * 24 * 60 + minute) as u64;
            let scheduled = start + chrono::Duration::seconds(day * 86_400 + minute * INTERVAL_SECS);

            // **Our network, once a minute, for everybody.**
            let (outage, recovering) = if network.outage_left > 0 {
                network.outage_left -= 1;
                if network.outage_left == 0 {
                    network.recovery_left = 3 + rng.below(9) as u32;
                }
                (true, false)
            } else if network.recovery_left > 0 {
                network.recovery_left -= 1;
                (false, true)
            } else if tick >= network.next_start && rng.below(4_000) == 0 {
                outages += 1;
                network.outage_left = 4 + rng.below(37) as u32;
                network.next_start = tick + 360;
                (true, false)
            } else {
                (false, false)
            };

            for (index, target) in targets.iter().enumerate() {
                if day >= target.until_day {
                    continue;
                }
                let late = schedule_jitter(&mut rng);
                let at = scheduled + chrono::Duration::milliseconds(late);
                // **The hot layer keeps whole seconds** (`ts()` is
                // `timestamp()`), so the sub-second part never lands.
                let at_us = if seconds {
                    (at.timestamp_micros() / 1_000_000) * 1_000_000
                } else {
                    at.timestamp_micros()
                };

                let state = &mut live[index];
                let (status, error, network_ok, latency) = if outage {
                    // **The network is down** — the request never came back.
                    timeouts += 1;
                    (None, "the request timed out", Some(false), None)
                } else if recovering && !flat {
                    // **It just came back** — the queue drains, the name is
                    // resolved again, the handshake is done again: slow. And
                    // now and then the backlog is deeper than a minute.
                    let slow = if rng.below(20) == 0 {
                        40_000 + rng.below(25_536) as i64
                    } else {
                        2_000 + rng.below(38_000) as i64
                    };
                    (Some(200), "", None, Some(slow))
                } else {
                    // **The baseline drifts** — in the flat control every
                    // check draws its own instead.
                    if flat {
                        state.base = state.usual;
                    } else {
                        drift(state, &mut rng);
                    }
                    if state.slow_left > 0 {
                        state.slow_left -= 1;
                    } else if !flat && rng.below(2_000) == 0 {
                        // **A slow period** — a deployment, a busy hour, a
                        // cold cache. It lasts, and then it is over.
                        state.slow_left = 10 + rng.below(110) as u32;
                        state.slow_factor = 3.0 + rng.unit() * 5.0;
                    }
                    let factor = if state.slow_left > 0 { state.slow_factor } else { 1.0 };
                    let mut latency = state.base * factor * (0.75 + rng.unit() * 0.5);
                    if rng.below(300) == 0 {
                        latency *= 5.0 + rng.unit() * 20.0;
                    }
                    let failed = rng.below(1000) < 5; // **five per thousand**
                    if failed {
                        failures += 1;
                        match rng.below(100) {
                            0..=59 => (Some(503), "the server answered with 503", None, Some(10 + rng.below(390) as i64)),
                            60..=79 => (Some(502), "the server answered with 502", None, Some(10 + rng.below(390) as i64)),
                            80..=89 => (Some(404), "the server answered with 404", None, Some(10 + rng.below(390) as i64)),
                            _ => {
                                timeouts += 1;
                                (None, "the request timed out", Some(false), None)
                            }
                        }
                    } else {
                        (Some(200), "", None, Some(latency as i64))
                    }
                };

                let latency = match latency {
                    Some(value) => {
                        raw_max = raw_max.max(value);
                        if value > MAX_LATENCY_MS {
                            clipped += 1;
                            MAX_LATENCY_MS
                        } else {
                            value
                        }
                    }
                    None => 0,
                };

                writeln!(
                    file,
                    "{},{},{},{},{},{},{},{}",
                    target.id,
                    target.url,
                    at_us,
                    if status == Some(200) { 1 } else { 0 },
                    status.map(|v| v.to_string()).unwrap_or_default(),
                    if status.is_none() { String::new() } else { latency.to_string() },
                    error,
                    network_ok.map(|v| if v { "1".to_string() } else { "0".to_string() }).unwrap_or_default(),
                )?;
                rows += 1;
            }
        }
    }
    file.flush()?;
    drop(file);

    println!("rows                 {rows}");
    println!("targets              {targets_count} (one decommissioned mid-window)");
    println!("failures             {failures} ({:.3}%)", 100.0 * failures as f64 / rows as f64);
    println!("timeouts             {timeouts} ({:.3}%)", 100.0 * timeouts as f64 / rows as f64);
    println!("network outages      {outages} (minutes, for everybody)");
    println!("latency              capped at {MAX_LATENCY_MS} ms · raw max {raw_max} ms · clipped {clipped} rows ({:.4}%)", 100.0 * clipped as f64 / rows as f64);
    println!("the schedule         every {INTERVAL_SECS} s, the check runs when it runs");

    // **The table, in the product's types** — `at` is a moment, not a number.
    let db = dir.join("uptime.duckdb");
    let _ = std::fs::remove_file(&db);
    let conn = Connection::open(&db)?;
    conn.execute_batch(&format!(
        "CREATE TABLE uptime_target_check AS
         SELECT target_id, url, make_timestamp(at_us) AS at, ok::BOOLEAN AS ok,
                NULLIF(status, '')::SMALLINT AS status, NULLIF(latency_ms, '')::BIGINT AS latency_ms,
                NULLIF(error, '') AS error, NULLIF(network_ok, '')::BOOLEAN AS network_ok
         FROM read_csv('{}', header = true, columns = {{
            'target_id': 'VARCHAR', 'url': 'VARCHAR', 'at_us': 'BIGINT', 'ok': 'INTEGER',
            'status': 'VARCHAR', 'latency_ms': 'VARCHAR', 'error': 'VARCHAR', 'network_ok': 'VARCHAR'}})",
        csv.display()
    ))?;

    for (name, version) in [("uptime_v1.parquet", ""), ("uptime_v2.parquet", ", PARQUET_VERSION 'v2'")] {
        let out = dir.join(name);
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM uptime_target_check ORDER BY \"at\") TO '{}' (FORMAT PARQUET, COMPRESSION ZSTD{version})",
            out.display()
        ))?;
        println!("{name:<20}{:>12} B", std::fs::metadata(&out)?.len());
    }
    println!("uptime.duckdb        {:>12} B", std::fs::metadata(&db)?.len());

    println!("the rows are also in {csv} — the control plane's SQLite loads from it", csv = csv.display());
    Ok(())
}
