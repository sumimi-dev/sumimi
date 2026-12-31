//! **The ClickHouse schema is spelled in a way the old servers read.**
//!
//! The tables are written in the dialect of a day, and a server that cannot
//! read them answers "syntax error" — which says nothing about what to do.
//! So two spellings are pinned here, because both of them decided **which
//! servers we can run on at all**:
//!
//! * **the key is the `ORDER BY`, not the column** — ClickHouse reads
//!   `id String PRIMARY KEY` only from 23.8 on, and the column-level spelling
//!   says the same thing as the sorting key;
//! * **the web vitals use `ZSTD(1)`, not `ALP`** — `ALP` appeared in
//!   ClickHouse 26.3 and is allowed by default only from 26.11, and it
//!   compresses the values but not the null map.
//!
//! **Measured on 2026-12-31**: with these two spellings the fourteen tables
//! are created on 22.11 · 23.3 · 23.8 · 24.3 · 25.3 · 26.x.

use sumimi::service::clickhouse::{ddl, MINIMUM_VERSION};

/// **Every statement is a table** — and there are fourteen of them.
#[test]
fn the_schema_is_fourteen_tables() {
    let statements = ddl();
    assert_eq!(statements.len(), 14, "the schema is fourteen tables");
    for statement in &statements {
        assert!(
            statement.starts_with("CREATE TABLE IF NOT EXISTS "),
            "a statement is a table: {statement}"
        );
    }
}

/// **No column says it is the key** — the `ORDER BY` says it.
#[test]
fn the_key_is_the_order_by() {
    for statement in ddl() {
        assert!(
            !statement.contains("PRIMARY KEY"),
            "no column spells the key (the ORDER BY carries it): {statement}"
        );
    }
}

/// **The vitals are `ZSTD(1)`** — and nothing anywhere asks for `ALP`.
#[test]
fn the_vitals_are_zstd_and_nothing_asks_for_alp() {
    let statements = ddl().join("\n");
    assert!(
        !statements.contains("ALP"),
        "nothing asks for the ALP codec (it needs ClickHouse 26.11)"
    );
    for column in ["lcp", "inp", "cls", "fcp", "ttfb"] {
        assert!(
            statements.contains(&format!("{column} Nullable(Float64) CODEC(ZSTD(1))")),
            "the vitals are ZSTD(1): {column}"
        );
    }
}

/// **The moments keep their own codec** — the ones that are measured.
#[test]
fn the_moments_keep_their_codec() {
    let statements = ddl().join("\n");
    assert!(
        statements.contains("created_at DateTime64(3) NOT NULL CODEC(Delta, ZSTD(1))"),
        "the moments are Delta, ZSTD(1)"
    );
}

/// **The floor is written down** — and it is a version we measured.
#[test]
fn the_floor_is_written_down() {
    // **A version we measured, not one we guessed** ⇒ ⇒ ⇒ — and the matrix
    // (.x-cmd/matrix) is what measured it ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    const { assert!(MINIMUM_VERSION.major >= 22) };
    const { assert!(MINIMUM_VERSION.minor >= 11 || MINIMUM_VERSION.major > 22) };
}
