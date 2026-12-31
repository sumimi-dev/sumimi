//! **Every country's own aggregate** — the map's hover.
//!
//! The breakdown gives one number per country (its visitors); the hover
//! wants the country's summary — the page views, the visitors and the
//! visits of that country.
//!
//! **The rule is the summary's rule** ⇒ ⇒ (the visitors and the visits are
//! counted over the groups that have at least one page view) ⇒ ⇒ ⇒ — so the
//! page views add up to the site's, and the people do not have to: a visitor
//! who came from two countries is counted in both.

use sumimi::service::models::Hit;
use sumimi::service::pool::Db;
use sumimi::service::storage::{ReportQuery, Storage, TimeRange};
use sumimi::service::testing::HitBuilder;

/// A temporary database with one website and a known amount of traffic.
fn database(name: &str) -> (Db, String) {
    let dir = std::env::temp_dir().join(format!("sumimi-country-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = Db::open(&dir.join("sumimi.duckdb"), "256MB").unwrap();

    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;

    let now = chrono::Utc::now().naive_utc();
    let hits = vec![
        hit(&website, "/one", "DE", "Berlin", "v1", "p1", now),
        hit(&website, "/two", "DE", "Berlin", "v1", "p1", now),
        hit(&website, "/one", "FR", "Paris", "v2", "p2", now),
    ];
    db.write_batch(&hits).unwrap();

    (db, website)
}

/// One page view, with the country filled in.
///
/// **The session and the visitor are named** ⇒ ⇒ (the same text always means
/// the same one ⇒ ⇒) — so two hits in one visit by one visitor are two rows
/// with one session and one visitor.
fn hit(
    website: &str,
    url: &str,
    region: &str,
    city: &str,
    visit: &str,
    visitor: &str,
    now: chrono::NaiveDateTime,
) -> Hit {
    HitBuilder::new(website, visit, visitor)
        .at(now)
        .url(url)
        .region(region)
        .subdivision(region)
        .city(city)
        .build()
}

/// The window the tests ask about.
fn window() -> TimeRange {
    TimeRange {
        start: chrono::Utc::now().naive_utc() - chrono::Duration::days(7),
        end: chrono::Utc::now().naive_utc() + chrono::Duration::days(1),
    }
}

/// The query for a website.
fn query(website: &str) -> ReportQuery {
    ReportQuery::new(website, window())
}

/// **The countries carry their own numbers, and the page views add up.**
#[test]
fn every_country_carries_its_own_numbers() {
    let (db, website) = database("numbers");
    let metrics = db.country_metrics(&query(&website)).unwrap();
    let summary = db.summary(&query(&website)).unwrap();

    let germany = metrics
        .iter()
        .find(|row| row.name == "DE")
        .expect("Germany is in the answer");
    let france = metrics
        .iter()
        .find(|row| row.name == "FR")
        .expect("France is in the answer");

    assert_eq!(germany.pageviews, 2, "two page views came from Germany");
    assert_eq!(germany.visitors, 1, "one visitor came from Germany");
    assert_eq!(germany.visits, 1, "one visit came from Germany");
    assert_eq!(france.pageviews, 1, "one page view came from France");
    assert_eq!(france.visitors, 1, "one visitor came from France");

    // **The page views add up** ⇒ ⇒ (they are rows ⇒ ⇒ and a row belongs
    // to one country) ⇒ ⇒.
    let pageviews: i64 = metrics.iter().map(|row| row.pageviews).sum();
    assert_eq!(
        pageviews, summary.pageviews,
        "the countries' page views add up to the site's"
    );

    // **The people do not have to add up** ⇒ ⇒ — the same visitor is
    // counted in every country they came from ⇒ ⇒ ⇒ — so the countries
    // carry at least the site's own number ⇒ ⇒.
    let visitors: i64 = metrics.iter().map(|row| row.visitors).sum();
    assert!(
        visitors >= summary.visitors,
        "the countries' visitors are at least the site's ({visitors} against {})",
        summary.visitors
    );
}

/// **The endpoint answers with the countries' own numbers.**
#[tokio::test]
async fn the_endpoint_answers_with_the_countries_own_numbers() {
    use axum::body::Body;
    use axum::http::StatusCode;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    let dir = std::env::temp_dir().join(format!("sumimi-country-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db_path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(Db::open(&db_path, "256MB").unwrap());
    let website = db
        .create_website("Example", Some("example.com"), 0, None, sumimi::service::db::NO_ORG)
        .unwrap()
        .id;
    let now = chrono::Utc::now().naive_utc();
    db.write_batch(&[
        hit(&website, "/one", "DE", "Berlin", "v1", "p1", now),
        hit(&website, "/two", "DE", "Berlin", "v1", "p1", now),
    ])
    .unwrap();

    let (writer, _handle) = sumimi::service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    struct WriterGuard(sumimi::service::writer::Writer);
    impl Drop for WriterGuard {
        fn drop(&mut self) {
            self.0.shutdown();
        }
    }
    let _guard = WriterGuard(writer.clone());

    let mut config = sumimi::service::config::Config::from_env_and_flags(
        sumimi::service::config::Paths::new(
            Some(dir.clone()),
            Some(db_path.clone()),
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
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin").unwrap();
    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance,
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let app = sumimi::service::api::router(state);
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();

    let request = axum::http::Request::builder()
        .uri(format!("/api/websites/{website}/stats/regions/metrics"))
        .header("authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let value: serde_json::Value = serde_json::from_slice(&body).unwrap();

    assert_eq!(status, StatusCode::OK, "the endpoint must answer");
    let rows = value.as_array().expect("the answer is a list");
    let germany = rows
        .iter()
        .find(|row| row["name"] == "DE")
        .expect("Germany is in the answer");
    assert_eq!(
        germany["pageviews"], 2,
        "the country carries its own page views"
    );
    assert_eq!(
        germany["visitors"], 1,
        "the country carries its own visitors"
    );
    assert_eq!(germany["visits"], 1, "the country carries its own visits");
}
