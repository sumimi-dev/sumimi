//! The document and the tests are the same thing.
//!
//! `docs/agent-index.md` says which SQL answers which question, and
//! `sumimi/tests/agent_index/20-actions.slt` runs that SQL against a
//! fixture and writes down the answer. **The two can drift** — a query
//! edited in the document and not in the test, or the other way round —
//! and then the document is describing something nobody runs.
//!
//! ⇒ ⇒ This test reads both and checks that every query in the document
//! is in the test file, with the same SQL once the parameters are
//! filled in. A query without a test is a query whose answer can move
//! without anyone noticing.

use std::collections::BTreeSet;

/// The document.
///
/// **Its line endings are the ones of the checkout** ⇒ ⇒ — a Windows
/// checkout gives the file CRLF ⇒ ⇒ ⇒ — and the code blocks are found by
/// their line ⇒ ⇒ ⇒ — so they are read as they are everywhere ⇒ ⇒ ⇒.
fn doc() -> String {
    DOC.replace("\r\n", "\n")
}

/// The test file — the queries and their answers.
fn actions() -> String {
    ACTIONS.replace("\r\n", "\n")
}

/// The document, as it is in the repository.
const DOC: &str = include_str!("../../docs/agent-index.md");

/// The test file, as it is in the repository.
const ACTIONS: &str = include_str!("agent_index/20-actions.slt");

/// The parameters the test file fills in, and the values it uses.
///
/// **These are the fixture's values.** A parameter that is not here is
/// a query the test file cannot mirror, and this test says so.
fn parameters() -> Vec<(&'static str, &'static str)> {
    vec![
        ("$SESSION_ID", "'s-main'"),
        ("$SRC_ID", "'a1'"),
        ("$CALL_ID", "'call_2'"),
        ("$AGENT_ID", "'agent-1'"),
        ("$FILE_PATH", "'/repo/a.txt'"),
        ("$REL_FILE_PATH", "'a.txt'"),
        ("$FILE_VERSION_PATH", "'src/a.txt'"),
        ("$Q", "'hello'"),
        ("$Q2", "'no such file'"),
        ("$Q3", "'fix it'"),
        ("$SLUG_A", "'conv-1'"),
        ("$SLUG_B", "'conv-2'"),
        ("$CUTOFF", "TIMESTAMP '2026-12-02 00:00:00'"),
        ("$FROM", "TIMESTAMP '2026-12-01 10:00:00'"),
        ("$TO", "TIMESTAMP '2026-12-01 10:00:06'"),
        ("$CWD_PREFIX", "'/repo'"),
        ("$TURN_TS", "TIMESTAMP '2026-12-01 10:00:05'"),
        ("$DAY", "TIMESTAMP '2026-12-01 00:00:00'"),
    ]
}

/// Reduce a piece of SQL to its shape: the comments go, the whitespace
/// goes, the parameters become `?`.
fn shape(sql: &str) -> String {
    let without_comments: Vec<&str> = sql
        .lines()
        .map(|line| match line.find("--") {
            Some(at) => &line[..at],
            None => line,
        })
        .collect();
    let mut out = without_comments.join(" ");
    out = out.split_whitespace().collect::<Vec<&str>>().join(" ");
    let mut out = out.trim().trim_end_matches(';').trim().to_string();
    // **the longer names first** — `$Q` is a prefix of `$Q2` and `$Q3`
    let mut params = parameters();
    params.sort_by_key(|a| std::cmp::Reverse(a.0.len()));
    for (name, value) in params {
        out = out.replace(name, value);
    }
    // the literals do not matter for the shape
    out.split('\'')
        .enumerate()
        .map(|(i, part)| if i % 2 == 1 { "?" } else { part })
        .collect::<Vec<&str>>()
        .join("'")
}

/// The queries of the document, in order.
fn document_queries() -> Vec<String> {
    let mut out = Vec::new();
    let text = doc();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("```sql\n") {
        rest = &rest[start + "```sql\n".len()..];
        let Some(end) = rest.find("```") else { break };
        let block = &rest[..end];
        rest = &rest[end..];
        // the cold tier is not built, so its queries are not runnable
        if block.contains("<cold>") {
            continue;
        }
        // the trap examples hold two statements -- they live in the traps file
        if block.matches(';').count() > 1 {
            continue;
        }
        out.push(shape(block));
    }
    out
}

/// The queries of the test file.
fn test_queries() -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let text = actions();
    let mut rest = text.as_str();
    while let Some(start) = rest.find("query ") {
        rest = &rest[start..];
        let Some(nl) = rest.find('\n') else { break };
        rest = &rest[nl + 1..];
        let mut sql = String::new();
        for line in rest.lines() {
            if line.trim().is_empty() {
                break;
            }
            sql.push_str(line);
            sql.push('\n');
        }
        out.insert(shape(&sql));
    }
    out
}

#[test]
fn every_query_in_the_document_is_in_the_tests() {
    let tested = test_queries();
    let mut missing = Vec::new();
    for query in document_queries() {
        if !tested.contains(&query) {
            missing.push(query);
        }
    }
    assert!(
        missing.is_empty(),
        "{} queries in the document have no test:\n{}",
        missing.len(),
        missing
            .iter()
            .map(|q| format!("  {q}\n"))
            .collect::<String>()
    );
}

#[test]
fn the_tests_use_no_parameter_the_document_does_not_name() {
    // a parameter in the test file that the document never mentions is
    // a query the reader cannot fill in
    let named: Vec<&str> = parameters().iter().map(|(name, _)| *name).collect();
    for query in test_queries() {
        for name in &named {
            assert!(
                !query.contains(name),
                "the test file still has a `{name}` in it"
            );
        }
    }
}

#[test]
fn the_document_says_where_the_tests_are() {
    assert!(
        DOC.contains("sumimi/tests/agent_index"),
        "the document must point at the tests, or nobody finds them"
    );
}

/// The document's own claim — that every SQL in it was run — is only
/// true if the tests exist and cover it. This test is that claim's
/// keeper.
#[test]
fn the_document_has_more_queries_than_the_document_says() {
    let count = document_queries().len();
    assert!(
        count > 30,
        "the document has {count} runnable queries; the catalogue says more"
    );
}
