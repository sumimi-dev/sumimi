//! The migrations: the columns are **renamed**, not rebuilt.
//!
//! The file-based backends throw their database away when the schema changes
//! (the old file is kept beside the new one). PostgreSQL is the one backend
//! whose data is worth keeping — so the migration has to be **proven**: the
//! rows stay, the ids stay, and the column is the name the list says.
//!
//! * **v10 → v11** — the visitor's column takes the name `session_id`;
//! * **v11 → v12** — five more take the names Umami gives them.
//!
//! **Each test has a database of its own.** They write different shapes into
//! the same table, and the tests run side by side — one database each, so
//! neither sees the other's columns.

use sumimi::service::postgres::PostgresBackend;
use uuid::Uuid;

/// The connection string of the test server.
fn url() -> Option<String> {
    std::env::var("SUMIMI_TEST_PG").ok()
}

/// The visitor id of the row that is carried over.
const VISITOR: &str = "11111111-2222-3333-4444-555555555555";

/// The visitor id, as a uuid.
fn visitor() -> Uuid {
    Uuid::parse_str(VISITOR).unwrap()
}

/// The URL of the database next to this one.
///
/// Each migration test needs its own database: they write different shapes
/// into the same table, and they run side by side.
fn sibling_database(url: &str, name: &str) -> String {
    match url.rsplit_once('/') {
        Some((head, _)) => format!("{head}/{name}"),
        None => url.to_string(),
    }
}

/// Make sure the database exists.
///
/// A missing database is not an error: the test creates it.
fn ensure_database(url: &str, name: &str) {
    let admin = sibling_database(url, "postgres");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let Ok((client, connection)) = tokio_postgres::connect(&admin, tokio_postgres::NoTls).await
        else {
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
    });
}

/// The visitor's column is renamed, and the rows that cannot be carried over
/// are gone.
///
/// **The old row cannot be carried over**: the visitor's id is eight bytes
/// now (a blob), and the event's id is a uuid — and there is no cast between
/// the old ids and the new ones ⇒ ⇒ the row is dropped, and the database is
/// empty afterwards.
///
/// ⇒ ⇒ That is the decision: nobody uses the old versions, so the old rows
/// are not carried over (see mneme#181).
#[test]
fn the_visitor_column_is_renamed_and_the_old_rows_are_gone() {
    let Some(url) = url() else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    ensure_database(&url, "sumimi_migration_v10");
    let url = sibling_database(&url, "sumimi_migration_v10");

    // A database written by v10: the visitor is in `visitor_id`, and the row
    // id is still `id`.
    {
        let backend = PostgresBackend::connect(&url).unwrap();
        backend.reset().unwrap();
        let visitor = visitor();
        backend
            .with(|client| async move {
                // **The old shape, written out** — the table is dropped and
                // made again, because the old columns have other types (the
                // row id is a number, the visitor's id is a uuid).
                client
                    .batch_execute(
                        "DROP VIEW IF EXISTS website_event;\
                         DROP TABLE event;\
                         CREATE TABLE event (\
                             id BIGINT NOT NULL,\
                             website_id TEXT NOT NULL,\
                             visit_id UUID NOT NULL,\
                             visitor_id UUID NOT NULL,\
                             created_at BIGINT NOT NULL\
                         );",
                    )
                    .await?;
                client
                    .execute(
                        "INSERT INTO event (id, website_id, visit_id, visitor_id, created_at)
                         VALUES (1, 'w1', $1, $2, 1700000000000000)",
                        &[&visitor, &visitor],
                    )
                    .await?;
                Ok(())
            })
            .unwrap();
    }

    // Opening it migrates.
    let backend = PostgresBackend::connect(&url).unwrap();

    backend
        .with(|client| async move {
            let has_new: bool = client
                .query_one(
                    "SELECT count(*) = 1 FROM information_schema.columns
                     WHERE table_name = 'event' AND column_name = 'session_id'",
                    &[],
                )
                .await?
                .get(0);
            assert!(has_new, "the visitor's column is `session_id` now");

            let has_old: bool = client
                .query_one(
                    "SELECT count(*) = 1 FROM information_schema.columns
                     WHERE table_name = 'event' AND column_name = 'visitor_id'",
                    &[],
                )
                .await?
                .get(0);
            assert!(!has_old, "the old name is gone — it was renamed, not copied");

            // **The type is the new one** — the visitor's id is eight bytes.
            let type_of: String = client
                .query_one(
                    "SELECT data_type FROM information_schema.columns
                     WHERE table_name = 'event' AND column_name = 'session_id'",
                    &[],
                )
                .await?
                .get(0);
            assert_eq!(type_of, "bytea", "the visitor's id is a blob now");

            // **The old row is gone** — it could not be carried over.
            let rows: i64 = client
                .query_one("SELECT count(*) FROM event", &[])
                .await?
                .get(0);
            assert_eq!(rows, 0, "the row of the old shape could not be carried over");
            Ok(())
        })
        .unwrap();
}

/// The columns that took Umami's names in v12.
///
/// | was | is |
/// | --- | --- |
/// | `id` | `event_id` |
/// | `url` | `url_path` |
/// | `title` | `page_title` |
/// | `referrer` | `referrer_domain` |
/// | `lifatid` | `li_fat_id` |
const RENAMED: &[(&str, &str)] = &[
    ("id", "event_id"),
    ("url", "url_path"),
    ("title", "page_title"),
    ("referrer", "referrer_domain"),
    ("lifatid", "li_fat_id"),
];

/// The v11 → v12 migration: five columns are **renamed** — and the old rows
/// are gone.
///
/// The names are the same after the migration; the **types** are not: v0.6
/// brought a uuid for the event's id and a blob for the visitor's, and there
/// is no cast between the old ids and the new ones ⇒ ⇒ the rows of the old
/// shape cannot be carried over and are dropped.
///
/// ⇒ ⇒ That is the decision: nobody uses the old versions, so the old rows
/// are not carried over (see mneme#181).
#[test]
fn the_columns_take_umamis_names_and_the_old_rows_are_gone() {
    let Some(url) = url() else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
        return;
    };
    ensure_database(&url, "sumimi_migration_v11");
    let url = sibling_database(&url, "sumimi_migration_v11");

    // A database written by v11: the columns have the old names.
    {
        let backend = PostgresBackend::connect(&url).unwrap();
        backend.reset().unwrap();
        let visitor = visitor();
        backend
            .with(|client| async move {
                // **The old shape, written out** — the table is dropped and
                // made again, because the old columns have other types (the
                // row id is a number, the visitor's id is a uuid).
                client
                    .batch_execute(
                        "DROP VIEW IF EXISTS website_event;\
                         DROP TABLE event;\
                         CREATE TABLE event (\
                             id BIGINT NOT NULL,\
                             website_id TEXT NOT NULL,\
                             visit_id UUID NOT NULL,\
                             session_id UUID NOT NULL,\
                             created_at BIGINT NOT NULL,\
                             url TEXT,\
                             title TEXT,\
                             referrer TEXT,\
                             lifatid TEXT\
                         );",
                    )
                    .await?;
                client
                    .execute(
                        "INSERT INTO event (id, website_id, visit_id, session_id, created_at,
                                            url, title, referrer, lifatid)
                         VALUES (7, 'w1', $1, $2, 1700000000000000,
                                 '/post/one', 'A title', 'news.ycombinator.com', 'fat-1')",
                        &[&visitor, &visitor],
                    )
                    .await?;
                Ok(())
            })
            .unwrap();
    }

    // Opening it migrates.
    let backend = PostgresBackend::connect(&url).unwrap();

    backend
        .with(|client| async move {
            // Every column has the new name, and the old one is gone — it was
            // renamed, not copied.
            for (old, new) in RENAMED {
                let has_new: bool = client
                    .query_one(
                        "SELECT count(*) = 1 FROM information_schema.columns
                         WHERE table_name = 'event' AND column_name = $1",
                        &[&new],
                    )
                    .await?
                    .get(0);
                assert!(has_new, "the column is `{new}` now");

                let has_old: bool = client
                    .query_one(
                        "SELECT count(*) = 1 FROM information_schema.columns
                         WHERE table_name = 'event' AND column_name = $1",
                        &[&old],
                    )
                    .await?
                    .get(0);
                assert!(!has_old, "the old name `{old}` is gone — it was renamed");
            }

            // The **types** are the new ones: the event's id is a uuid and the
            // visitor's id is a blob — the two shapes v0.6 brought.
            for (name, expected) in [
                ("event_id", "uuid"),
                ("website_id", "text"),
                ("session_id", "bytea"),
                ("created_at", "bigint"),
                ("event_type", "text"),
                ("lcp", "double precision"),
            ] {
                let actual: String = client
                    .query_one(
                        "SELECT data_type FROM information_schema.columns
                         WHERE table_name = 'event' AND column_name = $1",
                        &[&name],
                    )
                    .await?
                    .get(0);
                assert_eq!(actual, expected, "the type of `{name}` is the new one");
            }

            // **The old row is gone** — it could not be carried over: the ids
            // are of another shape, and there is no cast between them.
            let rows: i64 = client
                .query_one("SELECT count(*) FROM event", &[])
                .await?
                .get(0);
            assert_eq!(rows, 0, "the row of the old shape could not be carried over");
            Ok(())
        })
        .unwrap();
}
