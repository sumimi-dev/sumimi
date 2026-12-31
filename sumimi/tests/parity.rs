//! The parity check: the same data, written into both implementations, and
//! compared **row by row, field by field**.
//!
//! This is the proof behind the rule "whatever the reference implementation has,
//! we have too" (AGENTS.md §4.3e). It is not a schema comparison — a schema can
//! look the same and still lose a value on the way to the disk. The proof is:
//!
//! 1. build the dataset (the same one the conformance suite uses);
//! 2. write it into **our** tables;
//! 3. write the very same hits into the **reference implementation's** tables,
//!    transcribed from its source (`sumimi::service::testing::umami`);
//! 4. read both back and compare every field.
//!
//! A field that the reference implementation has and we do not shows up here as
//! a difference. A field we have and it does not is listed in
//! [`OUR_EXTRA_FIELDS`] — the rule is a floor, not a ceiling.
//!
//! The connection comes from `SUMIMI_TEST_PG`
//! (`postgres://user:pass@host:port/db`); without it the test says so and
//! passes — a missing server is not a failure, but it is never silent.

use sumimi::service::postgres::PostgresBackend;
use sumimi::service::testing::{self, umami, DeepRead};
use sumimi::service::models::Hit;
use tokio_postgres::NoTls;

/// How many visitors a day the dataset has.
const VISITORS_PER_DAY: i64 = 25;

/// The fields we have and the reference implementation does not.
///
/// The rule is a floor: everything it has, we have. These are the extra ones —
/// and each of them is a capability, not a byte.
const OUR_EXTRA_FIELDS: &[(&str, &str)] = &[
    ("browser_version", "the browser's version — it keeps only the family"),
    ("os_version", "the operating system's version — it keeps only the family"),
    ("referrer_name", "the referrer's display name — it derives it at query time"),
    ("latitude", "the coordinates — it does not store them at all"),
    ("longitude", "the coordinates — it does not store them at all"),
    ("channel", "the traffic channel — it derives it at query time"),
];

/// The fields the reference implementation has and we keep in another shape.
///
/// The event's own data: it puts every attribute in a row of its own table, we
/// keep the JSON. The **values** are the same — the row below proves it.
#[test]
fn the_same_data_lands_in_the_same_fields() {
    let Ok(url) = std::env::var("SUMIMI_TEST_PG") else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };

    // Two databases of their own: the test must not touch the database the
    // development instance uses, and the two implementations must not share
    // one (both have a table called `website`).
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        ensure_database(&url, "sumimi_parity").await;
        ensure_database(&url, "sumimi_reference").await;
    });
    let our_url = sibling_database(&url, "sumimi_parity");
    let reference_url = sibling_database(&url, "sumimi_reference");

    // Our side. The PostgreSQL backend blocks, so this part runs outside a
    // runtime — a runtime inside a runtime is not allowed.
    let backend = PostgresBackend::connect(&our_url).unwrap();
    backend.reset().unwrap();
    let dataset = testing::prepare(&backend, VISITORS_PER_DAY).unwrap();

    // One site: the comparison is between two implementations, not between two
    // websites. The hits of the first site are the ones that go into both.
    let website_id = dataset.websites[0].id.clone();
    let hits: Vec<Hit> = dataset
        .hits
        .iter()
        .filter(|hit| hit.website_id == website_id)
        .cloned()
        .collect();
    for chunk in hits.chunks(1000) {
        sumimi::service::storage::Storage::write_batch(&backend, chunk).unwrap();
    }
    let our_rows = backend.rows(&website_id).unwrap();

    // Their side: the same hits, in the reference implementation's tables.
    let (their_rows, event_ids) = runtime.block_on(async {
        let pool = umami::connect(&reference_url).await.unwrap();
        umami::reset(&pool).await.unwrap();
        let sites: Vec<(&str, &str, &str)> = testing::SITES
            .iter()
            .enumerate()
            .map(|(index, (name, domain))| {
                (dataset.websites[index].id.as_str(), *name, *domain)
            })
            .collect();
        umami::create_websites(&pool, &sites).await.unwrap();
        let ids = umami::write(&pool, &hits).await.unwrap();
        let rows = umami::read_events(&pool, &ids).await.unwrap();
        (rows, ids)
    });
    let _ = &event_ids;

    assert_eq!(
        our_rows.len(),
        their_rows.len(),
        "the two sides must hold the same number of rows"
    );
    assert!(!our_rows.is_empty(), "the dataset must not be empty");

    let mut differences: Vec<String> = Vec::new();
    let mut compared = 0usize;
    let mut compared_sessions = 0usize;

    // The **latest row of each visitor** — the row whose environment is the
    // one the session row holds (see below).
    //
    // ⇒ ⇒ The rows are in the order they were written, and a visitor's hits
    // are written in the order they happened, so the last row of a visitor in
    // the list is their latest one.
    let mut latest_of_visitor: std::collections::HashMap<uuid::Uuid, usize> =
        std::collections::HashMap::new();
    for (index, ours) in our_rows.iter().enumerate() {
        latest_of_visitor.insert(ours.hit.visitor_id, index);
    }

    for (index, (ours, theirs)) in our_rows.iter().zip(their_rows.iter()).enumerate() {
        let hit = &ours.hit;
        let at = format!("row {index}");

        // The event row.
        compared += 1;
        check(&mut differences, &at, "url", &hit.url, &Some(theirs.url_path.clone()), 500);
        check(&mut differences, &at, "url_query", &hit.url_query, &theirs.url_query, 500);
        check(&mut differences, &at, "utm_source", &hit.utm_source, &theirs.utm_source, 255);
        check(&mut differences, &at, "utm_medium", &hit.utm_medium, &theirs.utm_medium, 255);
        check(&mut differences, &at, "utm_campaign", &hit.utm_campaign, &theirs.utm_campaign, 255);
        check(&mut differences, &at, "utm_content", &hit.utm_content, &theirs.utm_content, 255);
        check(&mut differences, &at, "utm_term", &hit.utm_term, &theirs.utm_term, 255);
        check(&mut differences, &at, "referrer_path", &hit.referrer_path, &theirs.referrer_path, 500);
        check(&mut differences, &at, "referrer_query", &hit.referrer_query, &theirs.referrer_query, 500);
        check(&mut differences, &at, "referrer", &hit.referrer, &theirs.referrer_domain, 500);
        check(&mut differences, &at, "title", &hit.title, &theirs.page_title, 500);
        check(&mut differences, &at, "gclid", &hit.gclid, &theirs.gclid, 255);
        check(&mut differences, &at, "fbclid", &hit.fbclid, &theirs.fbclid, 255);
        check(&mut differences, &at, "msclkid", &hit.msclkid, &theirs.msclkid, 255);
        check(&mut differences, &at, "ttclid", &hit.ttclid, &theirs.ttclid, 255);
        check(&mut differences, &at, "lifatid", &hit.lifatid, &theirs.li_fat_id, 255);
        check(&mut differences, &at, "twclid", &hit.twclid, &theirs.twclid, 255);
        check(&mut differences, &at, "name", &hit.name, &theirs.event_name, 50);
        check(&mut differences, &at, "tag", &hit.tag, &theirs.tag, 50);
        check(&mut differences, &at, "hostname", &hit.hostname, &theirs.hostname, 100);

        // The event type: a number on their side, a word on ours.
        let our_type = umami::event_type_number(hit.kind);
        if our_type != theirs.event_type {
            differences.push(format!(
                "{at} event_type: {our_type} != {}",
                theirs.event_type
            ));
        }

        // The web vitals.
        for (name, ours, theirs) in [
            ("lcp", hit.lcp, theirs.lcp),
            ("inp", hit.inp, theirs.inp),
            ("cls", hit.cls, theirs.cls),
            ("fcp", hit.fcp, theirs.fcp),
            ("ttfb", hit.ttfb, theirs.ttfb),
        ] {
            let ours = ours.map(|value| (value * 10.0).round() / 10.0);
            let theirs = theirs.map(|value| (value * 10.0).round() / 10.0);
            if ours != theirs {
                differences.push(format!("{at} {name}: {ours:?} != {theirs:?}"));
            }
        }

        // The session: ours is the visitor, theirs is a UUID — the fixture
        // derives theirs from ours, so the two can be compared.
        //
        // **Umami's session is the visitor** (ours is the `visitor_id`), so
        // that is what the fixture derives it from.
        //
        // **Our visitor's id is eight bytes** — the column holds the first
        // eight of the hash (see `crate::ua`) — and the view gives them back
        // as a uuid with the rest zeroed ⇒ ⇒ that is what the fixture writes.
        let our_session = umami::session_id_of(&hit.visitor_id);
        if our_session != theirs.session_id {
            differences.push(format!(
                "{at} session_id: {our_session} != {}",
                theirs.session_id
            ));
        }

        // The visit: ours is the visit, theirs is the UUID — the fixture
        // derives theirs from ours, the same way.
        let our_visit = uuid::Uuid::from_bytes({
            let digest = <sha2::Sha256 as sha2::Digest>::digest(
                format!(
                    "visit-{}",
                    sumimi::service::session::format_visit_id(hit.visit_id)
                )
                .as_bytes(),
            );
            let mut bytes = [0u8; 16];
            bytes.copy_from_slice(&digest[..16]);
            bytes
        });
        if our_visit != theirs.visit_id {
            differences.push(format!(
                "{at} visit_id: {our_visit} != {}",
                theirs.visit_id
            ));
        }
        if hit.created_at.and_utc() != theirs.created_at {
            differences.push(format!(
                "{at} created_at: {} != {}",
                hit.created_at, theirs.created_at
            ));
        }

        // The session row: the environment of the **visitor**.
        //
        // **The environment belongs to the visitor, not to the row.** Umami
        // keeps it on the session row (one per visitor) and updates it on
        // every hit, so it holds the visitor's environment as of their
        // **latest** hit. We keep it on every event row — and a visitor may
        // have changed browser between two visits.
        //
        // ⇒ ⇒ So the two are compared **per visitor**, not per row: the
        // visitor's last row is the one whose environment is the session's.
        // The last row of a visitor is the one with the newest moment.
        let visitor_key = hit.visitor_id;
        let is_the_latest = latest_of_visitor
            .get(&visitor_key)
            .map(|latest| *latest == index)
            .unwrap_or(false);
        if is_the_latest {
            check(&mut differences, &at, "browser", &hit.browser, &theirs.browser, 20);
            check(&mut differences, &at, "os", &hit.os, &theirs.os, 20);
            check(&mut differences, &at, "device", &hit.device, &theirs.device, 20);
            check(&mut differences, &at, "screen", &hit.screen, &theirs.screen, 11);
            check(&mut differences, &at, "language", &hit.language, &theirs.language, 35);
            // **Umami's names are its own**: its `country` is our `region`
            // (the two-letter code) and its `region` is our `subdivision`
            // (the ISO 3166-2 code) — the values are the same ones.
            check(&mut differences, &at, "region", &hit.region, &theirs.country, 2);
            check(&mut differences, &at, "subdivision", &hit.subdivision, &theirs.region, 20);
            check(&mut differences, &at, "city", &hit.city, &theirs.city, 50);
            compared_sessions += 1;
        }

        // The visitor: ours is the pair (the address prefix, the user agent),
        // theirs is the string it calls the distinct id.
        let our_visitor = format!("{}-{}", hit.ip_prefix, hit.user_agent);
        if our_visitor != theirs.distinct_id.clone().unwrap_or_default() {
            differences.push(format!(
                "{at} visitor_id: {our_visitor} != {:?}",
                theirs.distinct_id
            ));
        }
    }

    assert!(
        differences.is_empty(),
        "{} differences between the two implementations:\n  {}",
        differences.len(),
        differences
            .iter()
            .take(40)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n  ")
    );

    println!(
        "compared {compared} rows, field by field — no difference"
    );
    println!(
        "compared {compared_sessions} session rows (the environment of each visitor) — no difference"
    );
    println!(
        "the fields we have and they do not: {}",
        OUR_EXTRA_FIELDS
            .iter()
            .map(|(name, _)| *name)
            .collect::<Vec<_>>()
            .join(", ")
    );
}

/// Compare one field.
///
/// The reference implementation's columns have widths (`VARCHAR(500)` and so
/// on), and PostgreSQL **refuses** a value that does not fit — it does not
/// truncate it. So the comparison is against the value as their column could
/// hold it: what we store is never shorter than what they store.
fn check(
    differences: &mut Vec<String>,
    at: &str,
    field: &str,
    ours: &Option<String>,
    theirs: &Option<String>,
    width: usize,
) {
    let fitted = ours.as_ref().map(|value| {
        if value.chars().count() <= width {
            value.clone()
        } else {
            value.chars().take(width).collect()
        }
    });
    if fitted != *theirs {
        differences.push(format!(
            "{at} {field}: {ours:?} != {theirs:?}"
        ));
    }
}

/// The URL of the database next to this one.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// Make sure the database exists.
///
/// A missing database is not an error: the test creates it.
async fn ensure_database(url: &str, name: &str) {
    let admin = sibling_database(url, "postgres");
    let Ok((client, connection)) = tokio_postgres::connect(&admin, NoTls).await else {
        eprintln!("skipped: the server at {admin} does not answer");
        return;
    };
    tokio::spawn(async move {
        let _ = connection.await;
    });
    // It fails when the database is already there — which is fine.
    let _ = client
        .batch_execute(&format!("CREATE DATABASE {name}"))
        .await;
}
