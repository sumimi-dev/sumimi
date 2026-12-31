//! **Kuma's data becomes this instance's uptime.**
//!
//! It is not a copy of Kuma — the shape is ours — but everything Kuma knows
//! comes across: the monitors, their intervals and their rules, their tags,
//! and every heartbeat they ever wrote.
//!
//! This is the test of that.

use std::path::PathBuf;

use sumimi::service::instance::SqliteInstance;
use sumimi::service::migrate;
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;

/// A unique temporary directory.
fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-kuma-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// **A Kuma's own database** — the tables the import reads.
fn kuma_db(path: &std::path::Path) {
    let conn = rusqlite::Connection::open(path).unwrap();
    for table in [
        "CREATE TABLE monitor (id INTEGER, name TEXT, type TEXT, url TEXT, hostname TEXT, interval INTEGER, retryInterval INTEGER, maxretries INTEGER, accepted_statuscodes TEXT, keyword TEXT, invert_keyword INTEGER, jsonPath TEXT, jsonPathOperator TEXT, expectedValue TEXT, upsideDown INTEGER, active INTEGER, paused INTEGER)",
        "CREATE TABLE heartbeat (id INTEGER, monitor_id INTEGER, status INTEGER, time INTEGER, msg TEXT, ping INTEGER, important INTEGER, duration INTEGER, retries INTEGER, response TEXT)",
        "CREATE TABLE tag (tag_id INTEGER, name TEXT, color TEXT)",
        "CREATE TABLE monitor_tag (monitor_id INTEGER, tag_id INTEGER)",
        "CREATE TABLE maintenance (id INTEGER, monitor_id INTEGER)",
        "CREATE TABLE incident (id INTEGER, monitor_id INTEGER)",
        "CREATE TABLE status_page (id INTEGER, title TEXT)",
        "CREATE TABLE notification (id INTEGER, name TEXT)",
        "CREATE TABLE proxy (id INTEGER, host TEXT)",
    ] {
        conn.execute_batch(table).unwrap();
    }
    conn.execute(
        "INSERT INTO monitor (id, name, type, url, hostname, interval, retryInterval, maxretries, accepted_statuscodes, keyword, invert_keyword, jsonPath, jsonPathOperator, expectedValue, upsideDown, active, paused) VALUES (1, 'The API', 'port', 'https://api.example.com', 'api.example.com', 30, 5, 2, '200-299', 'ready', 0, '$.status', '==', 'ok', 0, 1, 0)",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO heartbeat (monitor_id, status, time, msg, ping, response) VALUES (1, 1, 1700000000000, NULL, 123, '{\"status\":\"ok\"}')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO heartbeat (monitor_id, status, time, msg, ping, response) VALUES (1, 0, 1700000030000, 'the connection was refused', NULL, NULL)",
        [],
    )
    .unwrap();
    conn.execute("INSERT INTO tag (tag_id, name) VALUES (7, 'production')", [])
        .unwrap();
    conn.execute("INSERT INTO monitor_tag (monitor_id, tag_id) VALUES (1, 7)", [])
        .unwrap();
    // **The things we do not have yet** — they must be counted, not dropped.
    conn.execute("INSERT INTO maintenance (id, monitor_id) VALUES (1, 1)", [])
        .unwrap();
    conn.execute("INSERT INTO incident (id, monitor_id) VALUES (1, 1)", [])
        .unwrap();
}

/// **The monitors, their rules and their heartbeats come across.**
#[test]
fn the_kuma_data_comes_across() {
    let dir = temp_dir("import");
    let kuma = dir.join("kuma.db");
    kuma_db(&kuma);

    let instance_path = dir.join("new").join("instance.sqlite");
    let instance = SqliteInstance::open(&instance_path).unwrap();
    let db = Db::open(&dir.join("new").join("data.duckdb"), "256MB").unwrap();

    let report = migrate::uptime_kuma(&db, &instance, Some(&kuma), None).unwrap();
    assert_eq!(report.events, 2, "both heartbeats came across");

    // **The monitor is registered** — with our id, its name, its address.
    let targets = instance.uptime_targets().unwrap();
    assert_eq!(targets.len(), 1, "one monitor came across");
    let target = &targets[0];
    assert_eq!(target.name, "The API");
    assert_eq!(target.url, "https://api.example.com");
    // **Kuma's `port` is our `tcp`.**
    assert_eq!(target.monitor_type, "tcp");
    // **Its rhythm is its own.**
    assert_eq!(target.interval_secs, 30);
    assert_eq!(target.max_retries, 2);
    assert_eq!(target.retry_interval_secs, 5);
    // **Its tags.**
    assert_eq!(target.tags, "[\"production\"]");
    // **Its rules** — Kuma's knobs, in our shape.
    let rules: serde_json::Value = serde_json::from_str(&target.rules).unwrap();
    assert_eq!(rules["acceptedStatuscodes"], "200-299");
    assert_eq!(rules["keyword"], "ready");
    assert_eq!(rules["jsonPath"], "$.status");
    assert_eq!(rules["expectedValue"], "ok");

    // **The heartbeats are checks** — one row each, under the monitor.
    let checks = db
        .uptime_checks(sumimi::service::db::NO_ORG, &target.id, 0, 100)
        .unwrap();
    assert_eq!(checks.len(), 2, "both heartbeats are checks");
    // **The one that answered** — Kuma's status 1 is our yes.
    let up = checks.iter().find(|check| check.is_up()).expect("one answered");
    assert_eq!(up.latency_ms, Some(123), "and it took 123 ms");
    // **The one that did not** — Kuma's status 0 is our no, and its message
    // is the reason.
    let down = checks.iter().find(|check| !check.is_up()).expect("one did not");
    assert!(
        down.error.as_deref().unwrap_or_default().contains("refused"),
        "and it says why"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// **The export alone is enough** — it has the monitors (and no heartbeats).
#[test]
fn the_export_alone_is_enough() {
    let dir = temp_dir("export");
    let export = dir.join("backup.json");
    std::fs::write(
        &export,
        r#"{"version":1,"monitorList":[{"id":3,"name":"The site","type":"http","url":"https://example.com","interval":60,"accepted_statuscodes":"201-299","upsideDown":true,"tags":["public"]}],"notificationList":[],"proxyList":[]}"#,
    )
    .unwrap();

    let instance_path = dir.join("new").join("instance.sqlite");
    let instance = SqliteInstance::open(&instance_path).unwrap();
    let db = Db::open(&dir.join("new").join("data.duckdb"), "256MB").unwrap();

    let report = migrate::uptime_kuma(&db, &instance, None, Some(&export)).unwrap();
    assert_eq!(report.events, 0, "the export has no heartbeats");

    let targets = instance.uptime_targets().unwrap();
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].name, "The site");
    assert_eq!(targets[0].interval_secs, 60);
    assert_eq!(targets[0].tags, "[\"public\"]");
    let rules: serde_json::Value = serde_json::from_str(&targets[0].rules).unwrap();
    assert_eq!(rules["acceptedStatuscodes"], "201-299");
    assert_eq!(rules["upsideDown"], true);

    let _ = std::fs::remove_dir_all(&dir);
}
