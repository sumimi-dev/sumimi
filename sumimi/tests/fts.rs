//! The full-text index: **the search that reads the shards**.
//!
//! ⇒ ⇒ **The index lives beside the shards** ⇒ ⇒ — one index per part ⇒ ⇒
//! ⇒ ⇒ — and it is derived ⇒ ⇒ ⇒ (the shards are the truth) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use sumimi::service::cold::OTEL_SITE;
use sumimi::service::pool::Db;
use sumimi::service::storage::Storage;

/// **The org the telemetry belongs to** — the tests' own.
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

/// **One record** — and the words the search will find.
fn a_record(at: i64, body: &str) -> (
    Vec<sumimi::service::otel::OtelResource>,
    Vec<sumimi::service::otel::OtelLog>,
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
        body: Some(body.to_string()),
        trace_id: Some("5b8efff798038103d269b633813fc60c".to_string()),
        ..Default::default()
    };
    (vec![resource], vec![log])
}

/// **The part of the org's tree** — the directory the shards and the index
/// are in.
fn the_tree(db: &Db) -> std::path::PathBuf {
    db.cold().otel_dir(ORG)
}

/// **The index is built beside the shards** — and the search finds the row.
///
/// ⇒ ⇒ **The record is old enough to be sealed** ⇒ ⇒ — and the seal moves it
/// ⇒ ⇒ into a shard ⇒ ⇒ ⇒ — and the fold gives the part its index ⇒ ⇒ ⇒.
#[test]
fn the_index_is_beside_the_shards_and_the_search_finds_the_row() {
    let directory = Temp::new("fts-search");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(old, "the payment gateway timed out");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();

    // **The cold tier's turn** — the day is due, so it becomes a shard.
    let sealed = db.seal_cold(0).unwrap();
    assert!(sealed.rows > 0, "the old record should have been sealed");
    db.finish_cold(&sealed.shards).unwrap();

    // **The fold** — and the index that comes with it.
    db.merge_cold(0).unwrap();

    let tree = the_tree(&db);
    let parts = sumimi::service::fts::parts_of(&tree);
    assert_eq!(parts.len(), 1, "the part should have an index: {tree:?}");

    // **The search finds the row** — and gives the body back.
    let hits = db.otel_search(ORG, "gateway", 10).unwrap();
    assert_eq!(hits.len(), 1, "the record should be found");
    assert_eq!(
        hits[0].body.as_deref(),
        Some("the payment gateway timed out"),
        "the body comes from the shard"
    );
    assert_eq!(hits[0].severity, Some(9), "the severity is named");
    assert_eq!(
        hits[0].trace_id.as_deref(),
        Some("5b8efff798038103d269b633813fc60c"),
        "the chain is named"
    );
    assert_eq!(hits[0].moment, old, "the moment is the row's");
}

/// **The words that are not there do not find anything.**
#[test]
fn the_search_finds_nothing_when_the_words_are_not_there() {
    let directory = Temp::new("fts-empty");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(old, "the payment gateway timed out");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    db.merge_cold(0).unwrap();

    let hits = db.otel_search(ORG, "kubernetes", 10).unwrap();
    assert!(hits.is_empty(), "the words are not there");
}

/// **The index goes with the shards** — the retention takes both.
///
/// ⇒ ⇒ **The index is derived** ⇒ ⇒ — so dropping it loses nothing ⇒ ⇒ ⇒.
#[test]
fn the_index_goes_with_the_shards() {
    let directory = Temp::new("fts-retention");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(old, "the payment gateway timed out");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    db.merge_cold(0).unwrap();

    let tree = the_tree(&db);
    assert_eq!(
        sumimi::service::fts::parts_of(&tree).len(),
        1,
        "the part has an index"
    );

    // **The retention takes the old shards** — and the index with them.
    sumimi::service::cold::delete_shards_before(
        db.cold(),
        &db.cold().otel_key(ORG),
        now - chrono::Duration::days(1),
    )
    .unwrap();

    assert!(
        sumimi::service::fts::parts_of(&tree).is_empty(),
        "the index should be gone with the shards: {tree:?}"
    );
}

/// **The tree is the org's own** — and it is where the index lives.
#[test]
fn the_tree_is_the_orgs_own() {
    let directory = Temp::new("fts-tree");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();
    let tree = the_tree(&db);
    assert!(
        tree.to_string_lossy().contains(ORG),
        "the tree is in the org's folder: {tree:?}"
    );
    assert!(
        tree.to_string_lossy().contains(OTEL_SITE),
        "and it is the telemetry's tree: {tree:?}"
    );
}

/// **The endpoint answers the search** — the words go in, the rows come out.
#[tokio::test(flavor = "multi_thread")]
async fn the_endpoint_answers_the_search() {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let directory = Temp::new("fts-endpoint");
    let path = directory.0.join("data.duckdb");
    let db = std::sync::Arc::new(sumimi::service::pool::Db::open(&path, "256MB").unwrap());

    let mut config = sumimi::service::config::Config::from_env_and_flags(
        sumimi::service::config::Paths::new(Some(directory.0.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();

    let (writer, _handle) = sumimi::service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    let _guard = WriterGuard(writer.clone());
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    let org = sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin")
        .unwrap();

    // **An old record** ⇒ ⇒ — old enough to be sealed and folded ⇒ ⇒ ⇒.
    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(old, "the payment gateway timed out");
    db.write_otel(&org, &resources, &logs, &[], &[], &[]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    db.merge_cold(0).unwrap();

    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    let request = Request::builder()
        .uri("/api/otel/search?q=gateway")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let hits = answer["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 1, "the record should be found: {answer}");
    assert_eq!(
        hits[0]["body"],
        serde_json::json!("the payment gateway timed out"),
        "the body comes from the shard"
    );
    assert_eq!(hits[0]["severity"], serde_json::json!(9), "the severity is named");
    assert!(
        hits[0]["built_at"].is_i64(),
        "the index says when it was built: {hits:?}"
    );

    writer.shutdown();
}

/// **The index is not rebuilt when nothing changed** — the fold rewrites the
/// shard every cycle ⇒ ⇒ — and the rows do not change ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The manifest says what the index is of** ⇒ ⇒ — the shards' names ⇒
/// ⇒ ⇒ — and it must not change when the index is not rebuilt ⇒ ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_index_is_not_rebuilt_when_nothing_changed() {
    let directory = Temp::new("fts-stable");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(old, "the payment gateway timed out");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();
    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    db.merge_cold(0).unwrap();

    let tree = the_tree(&db);
    let parts = sumimi::service::fts::parts_of(&tree);
    assert_eq!(parts.len(), 1, "the part has an index");
    let part_dir = tree.join(&parts[0].0);
    let built = sumimi::service::fts::built_at(&part_dir);
    assert!(built.is_some(), "the index says when it was built");

    // **The fold again** ⇒ ⇒ — and the index is left alone ⇒ ⇒ ⇒.
    db.merge_cold(0).unwrap();
    assert_eq!(
        sumimi::service::fts::built_at(&part_dir),
        built,
        "the index should not be rebuilt when the shards are the same"
    );
}

/// **The Chinese words are searched** — the logs of our users are in Chinese.
#[test]
fn the_chinese_words_are_searched() {
    let directory = Temp::new("fts-chinese");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(fresh, "订单创建失败：payment gateway timeout");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();
    db.reindex_hot().unwrap();

    // **The Chinese words** ⇒ ⇒ — the words of the sentence ⇒ ⇒ ⇒.
    let hits = db.otel_search(ORG, "订单", 10).unwrap();
    assert_eq!(hits.len(), 1, "the Chinese words should be found");
    assert_eq!(
        hits[0].body.as_deref(),
        Some("订单创建失败：payment gateway timeout"),
        "and the body comes back"
    );

    // **And the English ones in the same sentence** ⇒ ⇒ — a mixed log is the
    // ⇒ ⇒ normal case ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let hits = db.otel_search(ORG, "payment", 10).unwrap();
    assert_eq!(hits.len(), 1, "the English words should be found too");
}

/// **The hot rows are searched too** — the ones that are not sealed yet.
///
/// ⇒ ⇒ **The hot index keeps the body** ⇒ ⇒ — there is no shard to fetch it
/// ⇒ ⇒ from ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_hot_rows_are_searched() {
    let directory = Temp::new("fts-hot");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    // **A fresh record** ⇒ ⇒ — two hours old ⇒ ⇒ — so it is not sealed ⇒ ⇒ ⇒.
    let now = chrono::Utc::now().naive_utc();
    let fresh = (now - chrono::Duration::hours(2)).and_utc().timestamp() * 1_000_000_000;
    let (resources, logs) = a_record(fresh, "the payment gateway timed out");
    db.write_otel(ORG, &resources, &logs, &[], &[], &[]).unwrap();

    // **Before the rebuild** ⇒ ⇒ — the index is not there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    assert!(
        db.otel_search(ORG, "gateway", 10).unwrap().is_empty(),
        "there is no index yet"
    );

    // **The rebuild** ⇒ ⇒ — the hot index is built from the rows ⇒ ⇒ ⇒.
    db.reindex_hot().unwrap();

    let hits = db.otel_search(ORG, "gateway", 10).unwrap();
    assert_eq!(hits.len(), 1, "the fresh record should be found");
    assert_eq!(
        hits[0].body.as_deref(),
        Some("the payment gateway timed out"),
        "the hot index keeps the body"
    );
    assert_eq!(hits[0].kind.as_deref(), Some("otel_log"), "it is a log");
}

/// **A span is searched too** — by its name.
#[test]
fn the_spans_are_searched() {
    let directory = Temp::new("fts-span");
    let db = Db::open(&directory.0.join("data.duckdb"), "128MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    let old = (now - chrono::Duration::days(9)).and_utc().timestamp() * 1_000_000_000;
    let resources = vec![sumimi::service::otel::OtelResource {
        resource_id: "res-1".to_string(),
        kind: "service".to_string(),
        ..Default::default()
    }];
    let span = sumimi::service::otel::OtelSpan {
        resource_id: "res-1".to_string(),
        scope_name: Some("sumimi".to_string()),
        trace_id: "5b8efff798038103d269b633813fc60c".to_string(),
        span_id: "eee19b7ec3c1b174".to_string(),
        name: "POST /checkout".to_string(),
        kind: "server".to_string(),
        start_timestamp: old,
        end_timestamp: Some(old + 50_000_000),
        status_code: Some(2),
        ..Default::default()
    };
    db.write_otel(ORG, &resources, &[], &[], &[span], &[]).unwrap();

    let sealed = db.seal_cold(0).unwrap();
    db.finish_cold(&sealed.shards).unwrap();
    db.merge_cold(0).unwrap();

    let hits = db.otel_search(ORG, "checkout", 10).unwrap();
    assert_eq!(hits.len(), 1, "the span should be found");
    assert_eq!(hits[0].kind.as_deref(), Some("otel_span"), "it is a span");
    assert_eq!(hits[0].status, Some(2), "and it failed");
}

/// **The writer stops when the guard is dropped** ⇒ ⇒ — and the guard is
/// dropped when the test ends, or when it fails ⇒ ⇒ ⇒.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// **The restore brings the shards back** — and the manifest says which files
/// are there ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The index does not come back** ⇒ ⇒ — it is derived ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[test]
fn the_restore_brings_the_shards_back() {
    use object_store::path::Path as ObjectPath;
    use object_store::{ObjectStore, PutPayload};
    use std::sync::Arc;

    let directory = Temp::new("fts-restore");
    let cold = directory.0.join("cold");
    std::fs::create_dir_all(&cold).unwrap();

    // **The bucket** ⇒ ⇒ — an address only a test can hold ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let store: Arc<dyn ObjectStore> = Arc::new(object_store::memory::InMemory::new());
    let target = sumimi::service::backup::Target {
        bucket: "b".to_string(),
        prefix: "p".to_string(),
        endpoint: None,
        region: None,
        access_key_id: "k".to_string(),
        secret_access_key: "s".to_string(),
    };

    // **Two shards and the manifest** ⇒ ⇒ — the list of them ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let shards = ["part=2026-11-02/otel_log.sumimi.1.2.parquet", "part=2026-11-09/otel_log.sumimi.3.4.parquet"];
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        for relative in shards {
            let key = target.key_of("shop", std::path::Path::new(relative));
            store
                .put(
                    &ObjectPath::from(key.as_str()),
                    PutPayload::from(format!("the bytes of {relative}")),
                )
                .await
                .unwrap();
        }
        let manifest = sumimi::service::backup::manifest_key(&target, "shop");
        store
            .put(
                &ObjectPath::from(manifest.as_str()),
                PutPayload::from(serde_json::to_vec(&shards).unwrap()),
            )
            .await
            .unwrap();
    });

    // **The restore** ⇒ ⇒ — the files come back into the cold tree ⇒ ⇒ ⇒ ⇒.
    let restored = runtime
        .block_on(sumimi::service::backup::restore_site(
            &store, &target, "shop", &cold,
        ))
        .unwrap();
    assert_eq!(restored.files, 2, "both shards came back");
    assert!(restored.bytes > 0, "and they carry bytes");

    for relative in shards {
        let path = cold.join("shop").join(relative);
        assert!(path.is_file(), "the shard is there: {}", path.display());
    }
    // **The index is not in the backup** ⇒ ⇒ — it is rebuilt ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    assert!(
        !cold.join("shop").join("part=2026-11-02").join("fts").exists(),
        "the index does not come back"
    );
}
