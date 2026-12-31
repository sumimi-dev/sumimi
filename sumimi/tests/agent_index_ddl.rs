//! The test schema and the collector's schema are the same schema.
//!
//! The agent index has one DDL, and it lives in the collector
//! (`service/examples/agent_index_exp.rs`). The tests
//! (`service/tests/agent_index/`) build their own table — they have to,
//! because a test cannot depend on somebody else's transcripts — and a
//! test against a *different* schema proves nothing.
//!
//! ⇒ ⇒ This test reads both and fails the build if they have drifted
//! apart. A column added to the collector and a column added to the
//! test schema are the same change, or this is red.
//!
//! It also checks the other way round: the columns the tests pin down
//! are the columns that exist.

use std::path::PathBuf;

/// The collector — it holds the DDL.
const COLLECTOR: &str = include_str!("../examples/agent_index_exp.rs");

/// The test schema.
const SCHEMA: &str = include_str!("agent_index/00-schema.slt");

/// Reduce a piece of SQL to its shape: the comments go, the whitespace
/// goes, and what is left is the statement itself.
fn normalize(sql: &str) -> String {
    let without_comments: Vec<&str> = sql
        .lines()
        .map(|line| match line.find("--") {
            Some(at) => &line[..at],
            None => line,
        })
        .collect();
    let mut out = without_comments.join(" ");
    out = out.split_whitespace().collect::<Vec<&str>>().join(" ");
    out.trim().trim_end_matches(';').trim().to_string()
}

/// The DDL out of the collector's source.
fn collector_ddl() -> String {
    let start = COLLECTOR
        .find("const DDL: &str = \"")
        .expect("the collector declares the DDL");
    let from = start + "const DDL: &str = \"".len();
    let end = COLLECTOR[from..]
        .find("\";")
        .expect("the collector's DDL is a plain string") + from;
    normalize(&COLLECTOR[from..end])
}

/// The DDL of one table, out of the test schema.
fn test_ddl(table: &str) -> String {
    let needle = format!("CREATE TABLE {table}");
    let start = SCHEMA
        .find(&needle)
        .unwrap_or_else(|| panic!("the test schema creates {table}"));
    let from = start + needle.len();
    let end = SCHEMA[from..].find(';').expect("the statement ends") + from;
    normalize(&SCHEMA[start..end])
}

/// The DDL of one table, out of the collector.
fn collector_table(table: &str) -> String {
    let needle = format!("CREATE TABLE {table}");
    let start = COLLECTOR
        .find(&needle)
        .unwrap_or_else(|| panic!("the collector declares {table}"));
    let from = start + needle.len();
    let end = COLLECTOR[from..].find(';').expect("the statement ends") + from;
    normalize(&COLLECTOR[start..end])
}

/// The column names of a DDL, in order.
fn columns(ddl: &str) -> Vec<String> {
    let body = ddl
        .split_once('(')
        .expect("a table has a body")
        .1
        .rsplit_once(')')
        .expect("a table body is closed")
        .0;
    body.split(',')
        .filter_map(|part| part.split_whitespace().next())
        .map(|name| name.to_string())
        .collect()
}

#[test]
fn the_test_schema_is_the_collectors_schema() {
    for table in ["agent_event", "agent_session_fact", "agent_file_version"] {
        assert_eq!(
            collector_table(table),
            test_ddl(table),
            "the agent index's schema and the test schema have drifted apart — \
             the collector's DDL is the one that counts ({table})"
        );
    }
}

#[test]
fn the_columns_the_tests_use_all_exist() {
    let have = columns(&collector_ddl());
    for column in [
        "producer",
        "provider",
        "session_id",
        "agent_id",
        "slug",
        "src_id",
        "src_parent_id",
        "parent_session_id",
        "parent_call_id",
        "kind",
        "ord",
        "msg_type",
        "role",
        "model",
        "ts",
        "ts_result",
        "duration_ms",
        "usage_input_tokens",
        "usage_output_tokens",
        "usage_cache_read_input_tokens",
        "usage_cache_write_input_tokens",
        "call_id",
        "tool_name",
        "type",
        "status",
        "turn_id",
        "prompt_id",
        "body",
        "in_cmd",
        "in_file",
        "in_desc",
        "attrs",
        "cwd",
        "git_branch",
    ] {
        assert!(
            have.iter().any(|name| name == column),
            "the tests use `{column}`, and the table has no such column"
        );
    }
}

/// The collector's DDL is what the tests read, so a change to it is a
/// change to what the product stores. This is the assertion that says
/// so out loud, so a reader of the test file knows what it is for.
#[test]
fn the_collector_is_where_the_ddl_lives() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("examples/agent_index_exp.rs");
    assert!(path.exists(), "the collector is at {}", path.display());
    assert!(collector_ddl().starts_with("CREATE TABLE agent_event"));
}
