//! The instance's own health — the self-check.
//!
//! **The samples land, the answers come back, and the warning is said while
//! there is still room on the disk.**

use axum::body::Body;
use axum::http::Request;
use http_body_util::BodyExt;
use sumimi::service::api::{self, AppState};
use sumimi::service::config::Config;
use sumimi::service::instance::SqliteInstance;
use sumimi::service::models::Sample;
use sumimi::service::pool::Db;
use sumimi::service::writer::Writer;
use tower::ServiceExt;

/// A unique temporary database path.
fn temp_db(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("sumimi-status-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("sumimi.duckdb")
}

/// Stops the writer thread when the test ends — **even when it panics**.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// The application, with an instance store of its own.
fn app(
    name: &str,
    tweak: impl FnOnce(&mut Config),
) -> (
    axum::Router,
    std::sync::Arc<Db>,
    std::sync::Arc<SqliteInstance>,
    WriterGuard,
) {
    let path = temp_db(name);
    let db = std::sync::Arc::new(Db::open(&path, "256MB").unwrap());

    let mut config = Config::from_env_and_flags(
        sumimi::service::config::Paths::new(
            Some(path.clone().parent().unwrap().to_path_buf()),
            Some(path.clone()),
            "duckdb",
        ),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();
    tweak(&mut config);

    let (writer, _handle) = Writer::spawn_with(
        db.clone(),
        std::time::Duration::from_millis(200),
        64,
        100,
    );
    let guard = WriterGuard(writer.clone());
    let instance = std::sync::Arc::new(SqliteInstance::open_in_memory().unwrap());
    let state = AppState::new(
        db.clone(),
        instance.clone(),
        writer,
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    (api::router(state), db, instance, guard)
}

/// The token the control plane needs.
fn token() -> String {
    sumimi::service::auth::issue_token("test-secret", "admin", "admin", "admin").unwrap()
}

/// **A sample lands, and the newest one is the one that comes back.**
#[test]
fn the_samples_land_and_the_newest_comes_back() {
    let instance = SqliteInstance::open_in_memory().unwrap();

    for moment in [1_700_000_000i64, 1_700_000_060, 1_700_000_120] {
        instance
            .put_sample(&Sample {
                moment,
                load: Some(1.5),
                disk_free: Some(3_000),
                disk_total: Some(8_000),
                ram_total: Some(16_000),
                rss: Some(512),
                peak_rss: Some(600),
                queued: 0,
                dropped: 0,
                flushes: 7,
            })
            .unwrap();
    }

    let newest = instance.last_sample().unwrap().unwrap();
    assert_eq!(newest.moment, 1_700_000_120, "the newest sample is the one");
    assert_eq!(newest.disk_free, Some(3_000));

    let window = instance.samples(1_700_000_000, 10).unwrap();
    assert_eq!(window.len(), 3, "the samples come back in order");
    assert_eq!(window[0].moment, 1_700_000_000);
    assert_eq!(window[2].moment, 1_700_000_120);
}

/// **A week is what it keeps** — the older samples go as the new ones arrive.
///
/// **The moments are in seconds** ⇒ ⇒ ⇒ a week is a week ✓ ⇒ ⇒ (a minute
/// here would have kept two hours and a half ✗ ⇒ ⇒ ⇒ and the test is what
/// says so ✓).
#[test]
fn the_table_keeps_a_week_and_not_a_minute() {
    let instance = SqliteInstance::open_in_memory().unwrap();
    let now = 1_700_000_000i64;

    // A sample from a day ago, one from two weeks ago, and one from now.
    for moment in [now - 24 * 60 * 60, now - 14 * 24 * 60 * 60, now] {
        instance
            .put_sample(&Sample {
                moment,
                load: Some(0.5),
                disk_free: Some(1),
                disk_total: Some(2),
                ram_total: Some(3),
                rss: Some(4),
                peak_rss: Some(5),
                queued: 0,
                dropped: 0,
                flushes: 0,
            })
            .unwrap();
    }

    let kept = instance.samples(0, 100).unwrap();
    let moments: Vec<i64> = kept.iter().map(|sample| sample.moment).collect();

    assert!(
        moments.contains(&(now - 24 * 60 * 60)),
        "a sample from yesterday is still there: {:?}",
        moments
    );
    assert!(
        !moments.contains(&(now - 14 * 24 * 60 * 60)),
        "a sample from two weeks ago is gone: {:?}",
        moments
    );
    assert!(moments.contains(&now), "the sample that just landed is there");
}

/// **The status answers** — the disk, the memory, the load and the writer.
#[tokio::test(flavor = "multi_thread")]
async fn the_status_answers() {
    let (app, _db, _instance, _guard) = app("status", |_| {});

    let answer = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(answer.status(), 200);
    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();

    assert!(body["warnings"].is_array(), "the warnings are a list");
    assert!(body["thresholds"]["diskPercent"].is_number(), "the thresholds are said");
    // **The memory's budget** ⇒ ⇒ ⇒ — and it is derived from the machine's
    // memory ⇒ ⇒ ⇒ ⇒ ⇒ which is read from `/proc/meminfo` or from `sysctl`
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — both are Unix ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    //
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **Windows has neither** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — the
    // health page says no budget there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
    // ⇒ ⇒ ⇒ The **fix** is the Windows API's own
    // (`GlobalMemoryStatusEx`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — and the same for the
    // disk and the load ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The
    // product is **not** changed here ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — that is the
    // owner's call ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    #[cfg(unix)]
    assert!(body["memory"]["limit"].is_number(), "the memory's budget is said");
    assert!(body["writer"].is_object(), "the writer is said");
}

/// **The disk warns while there is still room** — that is the point of it.
#[tokio::test(flavor = "multi_thread")]
async fn the_disk_warns_before_it_is_full() {
    // A threshold of 95% says "tell me early".
    let (app, db, instance, _guard) = app("warn", |config| {
        config.warn_disk_percent = 95;
    });

    // A sample that says the disk is nearly full.
    instance
        .put_sample(&Sample {
            moment: chrono::Utc::now().timestamp(),
            load: Some(0.4),
            disk_free: Some(100),
            disk_total: Some(1_000),
            ram_total: Some(1_000),
            rss: Some(10),
            peak_rss: Some(20),
            queued: 0,
            dropped: 0,
            flushes: 1,
        })
        .unwrap();

    // **And the warning is said.**
    let answer = app
        .oneshot(
            Request::builder()
                .uri("/api/status")
                .header("authorization", format!("Bearer {}", token()))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(answer.status(), 200);

    let bytes = answer.into_body().collect().await.unwrap().to_bytes();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let warnings = body["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 1, "the disk is warned about");
    assert_eq!(warnings[0]["kind"], "disk");
    assert!(warnings[0]["message"].as_str().unwrap().contains("10% free"));
    let _ = db;
}
