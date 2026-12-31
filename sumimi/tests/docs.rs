//! The documentation site — served at `/docs` from a directory beside the
//! executable.
//!
//! It used to be embedded in the binary, so that a server installed with
//! `cargo install` had the whole site at `/docs` with nothing else to deploy.
//! But the documentation is the website's content (the site is built from
//! `service/docs/`), it is 2.6 MB, and it was in every binary — so the
//! release archive carried the same bytes twice. Now the instance serves it
//! from a directory, and the directory is the only copy.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{header, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;

use sumimi::service::api::{self, AppState};
use sumimi::service::config::{Config, Paths};
use sumimi::service::pool::Db;
use sumimi::service::writer::Writer;

/// Stops the writer thread when the test ends — **even when it panics**.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// A unique temporary directory.
///
/// The tests run in parallel, and the process id alone is not unique enough:
/// two of them would share a path, and one would delete the other's database
/// while it was open. The counter makes every call its own directory.
fn temp_dir(name: &str) -> PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "sumimi-docs-{name}-{}-{unique}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Build the application with the given documentation directory.
/// **Where the documentation site is** — the repository's root, not this
/// crate's directory.
///
/// **The site is the website's content** ⇒ ⇒ — it is published to
/// sumimi.dev and copied into the release beside the executable ⇒ ⇒ ⇒ — so
/// it is not part of the crate ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn docs_dir() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("docs")
}

fn app(docs_dir: PathBuf) -> (axum::Router, WriterGuard) {
    let dir = temp_dir("app");
    let path = dir.join("sumimi.duckdb");
    let db = Arc::new(Db::open(&path, "256MB").unwrap());

    let mut config = Config::from_env_and_flags(
        Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        Some(docs_dir),
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();

    let (writer, _handle) = Writer::spawn(db.clone(), Duration::from_millis(200), 1000);
    let guard = WriterGuard(writer.clone());

    let instance = Arc::new(sumimi::service::instance::SqliteInstance::open_in_memory().unwrap());

    let state = AppState::new(
        db.clone(),
        instance,
        writer.clone(),
        Arc::new(config),
        Arc::new("test-secret".to_string()),
    );

    (api::router(state), guard)
}

/// Ask for a path and return the status, the content type and the body.
async fn get(app: &axum::Router, uri: &str) -> (StatusCode, String, String) {
    let request = Request::builder().uri(uri).body(Body::empty()).unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        content_type,
        String::from_utf8_lossy(&bytes).to_string(),
    )
}

/// The documentation is served from the directory beside the executable.
///
/// The point of this test: the whole site is there, file by file — the
/// index, the pages, the assets.
#[tokio::test]
async fn the_documentation_is_served_from_the_directory() {
    let docs = docs_dir();
    let (app, _guard) = app(docs.clone());

    // The index.
    let (status, content_type, body) = get(&app, "/docs").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("text/html"), "{content_type}");
    assert!(
        body.to_lowercase().contains("<html") || body.to_lowercase().contains("<!doctype"),
        "the index is not HTML"
    );

    // A page of the site — the articles are at the root of the site, so the
    // server serves them at `/docs/install/`.
    let (status, content_type, body) = get(&app, "/docs/install/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("text/html"), "{content_type}");
    assert!(body.contains("Sumimi"), "the page is not the one we wrote");

    // The documentation section, and the blog.
    let (status, content_type, body) = get(&app, "/docs/docs/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("text/html"), "{content_type}");
    assert!(body.contains("Documentation"), "the section page is not the one we wrote");

    let (status, content_type, body) = get(&app, "/docs/blog/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("text/html"), "{content_type}");
    assert!(body.contains("Blog"), "the blog index is not the one we wrote");

    // The stylesheet.
    let (status, content_type, body) = get(&app, "/docs/assets/style.css").await;
    assert_eq!(status, StatusCode::OK);
    assert!(content_type.contains("text/css"), "{content_type}");
    assert!(!body.is_empty());

    // A page that does not exist.
    let (status, _, _) = get(&app, "/docs/nope.html").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Without a directory there is no documentation — **and that is the point**.
///
/// The documentation is not in the binary: it was 2.6 MB in every binary,
/// and the release archive carried the same bytes twice (once in the
/// binary, once in the directory).
#[tokio::test]
async fn without_a_directory_there_is_no_documentation() {
    // A directory that does not exist — what `cargo install` leaves behind.
    let missing = temp_dir("missing").join("not-there");
    let (app, _guard) = app(missing);

    let (status, _, _) = get(&app, "/docs").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _, _) = get(&app, "/docs/install/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// The documentation on disk wins — a user may have edited it.
#[tokio::test]
async fn the_documentation_on_disk_wins() {
    let dir = temp_dir("disk");
    std::fs::write(dir.join("index.html"), "<!doctype html><title>mine</title>").unwrap();
    std::fs::create_dir_all(dir.join("assets")).unwrap();
    std::fs::write(dir.join("assets/style.css"), "/* mine */").unwrap();

    let (app, _guard) = app(dir.clone());

    let (status, _, body) = get(&app, "/docs").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("mine"), "the on-disk copy did not win: {body}");

    let (status, _, body) = get(&app, "/docs/assets/style.css").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("mine"), "the on-disk copy did not win: {body}");
}

/// Every file of the site is served — one by one.
#[tokio::test]
async fn every_documentation_file_is_served() {
    let docs = docs_dir();
    let mut on_disk = Vec::new();
    for entry in walk(&docs) {
        let name = entry
            .strip_prefix(&docs)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        on_disk.push(name);
    }
    on_disk.sort();
    assert!(on_disk.len() >= 10, "the site has {on_disk:?}");

    // The check goes through the server: every file on disk has to be served.
    let (app, _guard) = app(docs.clone());

    for name in &on_disk {
        let (status, _, body) = get(&app, &format!("/docs/{name}")).await;
        assert_eq!(status, StatusCode::OK, "{name} is not served");
        assert!(!body.is_empty(), "{name} is empty");
    }
}

/// Every file under a directory.
fn walk(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return files,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(walk(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// The site path of every page of the documentation site.
///
/// A page is an `index.html` under the docs directory: the site is served from
/// the root, so `/install/index.html` is `/install/`.
fn site_paths(docs: &std::path::Path) -> Vec<String> {
    let mut paths = Vec::new();
    for file in walk(docs) {
        if file.file_name().and_then(|name| name.to_str()) != Some("index.html") {
            continue;
        }
        let relative = file
            .strip_prefix(docs)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        // `install/index.html` → `/install/`; `index.html` → `/`.
        let directory = relative.trim_end_matches("index.html");
        paths.push(format!("/{directory}"));
    }
    paths.sort();
    paths
}

/// The SEO of the site: every page says what it is, and the sitemap lists
/// exactly the pages that exist.
///
/// The site is plain HTML with no build step — so nothing keeps the sitemap and
/// the pages in step but a test.
#[test]
fn the_site_is_indexed_properly() {
    let docs = docs_dir();
    let pages = site_paths(&docs);
    assert!(pages.len() >= 10, "expected the whole site, found {pages:?}");

    // Every page: one title, one description, one canonical, one h1.
    for path in &pages {
        let file = docs.join(path.trim_start_matches('/').trim_end_matches('/'));
        let file = if path == "/" {
            docs.join("index.html")
        } else {
            file.join("index.html")
        };
        let html = std::fs::read_to_string(&file)
            .unwrap_or_else(|err| panic!("{}: {err}", file.display()));

        assert!(
            html.contains("<title>") && html.matches("<title>").count() == 1,
            "{path} needs exactly one title"
        );
        assert!(
            html.contains("<meta name=\"description\""),
            "{path} needs a description"
        );
        assert!(
            html.contains("<link rel=\"canonical\""),
            "{path} needs a canonical URL"
        );
        assert!(
            html.matches("<h1").count() == 1,
            "{path} needs exactly one h1"
        );
        assert!(
            html.contains("property=\"og:title\"") && html.contains("property=\"og:image\""),
            "{path} needs the Open Graph tags"
        );
        assert!(
            html.contains("application/ld+json"),
            "{path} needs its structured data"
        );
    }

    // The sitemap lists exactly the pages that exist.
    let sitemap = std::fs::read_to_string(docs.join("sitemap.xml")).expect("sitemap.xml exists");
    let mut listed = Vec::new();
    for chunk in sitemap.split("<loc>").skip(1) {
        let url = chunk.split("</loc>").next().unwrap_or("");
        listed.push(
            url.strip_prefix("https://sumimi.dev")
                .unwrap_or_else(|| panic!("{url} is not on the site"))
                .to_string(),
        );
    }
    listed.sort();
    assert_eq!(
        listed, pages,
        "the sitemap and the pages disagree — a page was added or moved"
    );

    // And robots.txt points at it.
    let robots = std::fs::read_to_string(docs.join("robots.txt")).expect("robots.txt exists");
    assert!(
        robots.contains("Sitemap: https://sumimi.dev/sitemap.xml"),
        "robots.txt does not point at the sitemap"
    );
}
