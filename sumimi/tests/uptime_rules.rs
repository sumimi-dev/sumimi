//! **The rules are judged** — every one of Kuma's knobs.
//!
//! The `jsonPath` knob was read out of Kuma and stored, and never judged:
//! the body was fetched and the rule was ignored. These are the tests for
//! that knob, and for the rule that cannot be judged at all.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sumimi::service::uptime::{Checker, Rules, STATUS_UNKNOWN};

/// **The org the checks belong to** — the tests' own.
const ORG: &str = "test-org";

/// A tiny HTTP server that answers everything with a body.
fn server(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.flush();
        }
    });
    port
}

/// A checker whose references point at a local server.
fn checker(reference_port: u16) -> Checker {
    let mut checker = Checker::with_timeout(Duration::from_secs(2));
    checker.references = vec![format!("http://127.0.0.1:{reference_port}/")];
    checker.reference_address = format!("127.0.0.1:{reference_port}");
    checker
}

/// The rules of a monitor whose rule is a path into the body.
fn path_rule(path: &str, operator: &str, expected: &str) -> Rules {
    Rules {
        json_path: Some(path.to_string()),
        json_path_operator: Some(operator.to_string()),
        expected_value: Some(expected.to_string()),
        ..Rules::default()
    }
}

/// **The JSON path rule is judged** — the value at the path is what the rule
/// says it should be.
#[test]
fn a_json_path_rule_is_judged() {
    let reference = server("ok");
    let body = server(r#"{"status":"ok","count":12}"#);

    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &path_rule("$.status", "==", "ok"),
    );
    assert!(verdict.is_up(), "the value at the path is what was expected");

    // **And the same path with another expectation is not up.**
    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &path_rule("$.status", "==", "bad"),
    );
    assert!(!verdict.is_up(), "the value at the path is not what was expected");
}

/// **A number at the path** is compared as a number.
#[test]
fn a_number_at_the_path_is_compared_as_a_number() {
    let reference = server("ok");
    let body = server(r#"{"count":12}"#);

    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &path_rule("$.count", ">", "10"),
    );
    assert!(verdict.is_up(), "12 is more than 10");

    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &path_rule("$.count", "<", "10"),
    );
    assert!(!verdict.is_up(), "12 is not less than 10");
}

/// **A path that is not in the body** is a rule that is not satisfied.
#[test]
fn a_path_that_is_not_in_the_body_is_not_up() {
    let reference = server("ok");
    let body = server(r#"{"status":"ok"}"#);

    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &path_rule("$.missing", "==", "ok"),
    );
    assert!(!verdict.is_up(), "there is no value at that path");
}

/// **A rule we cannot judge says so** — the body is not JSON, so the check
/// is unknown and not down.
#[test]
fn a_rule_we_cannot_judge_says_so() {
    let reference = server("ok");
    let body = server("this is not json");

    let check = checker(reference).record(
        &sumimi::service::uptime::UptimeAsk {
            target_id: "t1".to_string(),
            url: format!("http://127.0.0.1:{body}/"),
            org_id: ORG.to_string(),
            rules: path_rule("$.status", "==", "ok"),
            control: Default::default(),
            kind: "http".to_string(),
            settings: Default::default(),
            maintenance: None,
            max_retries: 0,
            retry_interval_secs: 0,
        },
    );
    assert_eq!(
        check.status, STATUS_UNKNOWN,
        "we cannot say the site is down — we cannot read the body"
    );
    assert!(
        check.error.as_deref().unwrap_or_default().contains("not JSON"),
        "and the row says why: {:?}",
        check.error
    );
}

/// **The ordinary rules still work** — the code and the keyword.
#[test]
fn the_ordinary_rules_still_work() {
    let reference = server("ok");
    let body = server(r#"{"status":"ok"}"#);

    let rules = Rules {
        accepted_statuscodes: Some("200-299".to_string()),
        ..Rules::default()
    };
    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &rules,
    );
    assert!(verdict.is_up(), "200 is in 200-299");

    let rules = Rules {
        keyword: Some("ready".to_string()),
        ..Rules::default()
    };
    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &rules,
    );
    assert!(!verdict.is_up(), "the body does not carry the word");
}

/// **A body that does not carry the word** is down, and the inverted word is
/// up.
#[test]
fn the_inverted_word_is_up() {
    let reference = server("ok");
    let body = server(r#"{"status":"ok"}"#);

    let rules = Rules {
        keyword: Some("ready".to_string()),
        invert_keyword: true,
        ..Rules::default()
    };
    let verdict = checker(reference).check_kind(
        "http",
        &format!("http://127.0.0.1:{body}/"),
        &rules,
    );
    assert!(verdict.is_up(), "the body does not carry the word");
}
