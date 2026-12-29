//! **The numbers the uptime says** — the availability and the state.
//!
//! Three things have to be true:
//!
//! * **a retry that ends up is not a failure** — the tries before the last
//!   one are pending, and a pending row is not a verdict;
//! * **a check we could not make is not a failure** — it is left out of the
//!   count;
//! * **a pending row is not a down address** — the round has not answered
//!   yet, so the address is not down.

use sumimi_service::uptime::{
    Availability, TargetState, UptimeCheck, STATUS_DOWN, STATUS_PENDING, STATUS_UNKNOWN,
    STATUS_UP,
};

/// **The org the checks belong to** — the tests' own.
const ORG: &str = "test-org";

/// A check with a status and nothing else.
fn check(status: i16, at: chrono::NaiveDateTime) -> UptimeCheck {
    UptimeCheck {
        status,
        http_code: None,
        latency_ms: Some(10),
        error: None,
        network_ok: None,
        is_final: true,
        ..UptimeCheck::new("t1", Some("https://a.example/".to_string()), at, ORG)
    }
}

/// **A retry that ends up** — the tries before the last one are pending, and
/// they do not drag the availability down.
#[test]
fn a_retry_that_ends_up_is_not_a_failure() {
    let now = chrono::Utc::now().naive_utc();
    let mut rows = vec![
        check(STATUS_PENDING, now - chrono::Duration::seconds(2)),
        check(STATUS_PENDING, now - chrono::Duration::seconds(1)),
    ];
    rows[0].is_final = false;
    rows[1].is_final = false;
    rows.push(check(STATUS_UP, now));

    let availability = Availability::of(&rows);
    assert_eq!(
        availability.percent, 100.0,
        "the round answered, so the site was up"
    );
    assert_eq!(availability.up, 1, "one verdict");
}

/// **A check we could not make** — no probe for this kind of monitor — is
/// left out of the count, and is counted as unknown.
#[test]
fn a_check_we_could_not_make_is_not_a_failure() {
    let now = chrono::Utc::now().naive_utc();
    let mut rows = vec![check(STATUS_UP, now - chrono::Duration::minutes(1))];
    rows.push(check(STATUS_UNKNOWN, now));

    let availability = Availability::of(&rows);
    assert_eq!(
        availability.percent, 100.0,
        "the one that answered was up"
    );
    assert_eq!(availability.unknown, 1, "and one could not say anything");
}

/// **A pending row is not a down address** — the round has not answered yet.
#[test]
fn a_pending_row_is_not_a_down_address() {
    let now = chrono::Utc::now().naive_utc();
    let mut row = check(STATUS_PENDING, now);
    row.is_final = false;
    let state = TargetState::of(&[row], 60);
    assert_ne!(state.state, "down", "the round has not answered yet");
    assert!(
        state.down.is_empty(),
        "and no address is said to be down"
    );
}

/// **A target we could not ask** is unknown, not down.
#[test]
fn a_target_we_could_not_ask_is_unknown() {
    let now = chrono::Utc::now().naive_utc();
    let state = TargetState::of(&[check(STATUS_UNKNOWN, now)], 60);
    assert_eq!(state.state, "unknown", "we cannot say it is down");
    assert_eq!(state.unknown.len(), 1, "and the address is in the unknown list");
    assert!(state.down.is_empty(), "and none is said to be down");
}

/// **A down answer is a down address** — the ordinary case still works.
#[test]
fn a_down_answer_is_a_down_address() {
    let now = chrono::Utc::now().naive_utc();
    let state = TargetState::of(&[check(STATUS_DOWN, now)], 60);
    assert_eq!(state.state, "down");
    assert_eq!(state.down.len(), 1);
}
