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

use sumimi::service::uptime::{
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

/// **The availability is weighted by time** (Kuma's rule) — a check that
/// stuck for five minutes weighs five minutes, and one that answered in a
/// second weighs a second.
#[test]
fn the_availability_is_weighted_by_time() {
    use sumimi::service::uptime::Availability;

    let at = chrono::Utc::now().naive_utc();
    let rows = vec![
        check(STATUS_UP, at - chrono::Duration::seconds(500)),
        check(STATUS_UP, at - chrono::Duration::seconds(200)),
        check(STATUS_DOWN, at - chrono::Duration::seconds(100)),
    ];
    // **The window** — the last beat lasts until its end.
    let window = Some((
        (at - chrono::Duration::seconds(500)).and_utc().timestamp(),
        at.and_utc().timestamp(),
    ));
    let availability = Availability::over(&rows, window);
    // **Four hundred seconds up** (the two up beats), **a hundred down** (the
    // last one) — so four fifths, not the two thirds the count would say.
    assert_eq!(
        availability.percent, 80.0,
        "the long up weighs more than the short down"
    );
    assert_eq!(availability.checks, 3);
}

/// **A group is the worst of its children** (Kuma's rule).
#[test]
fn a_group_is_the_worst_of_its_children() {
    use sumimi::service::uptime::group_state;

    assert_eq!(group_state(&[]), "none", "a group with no children says nothing");
    assert_eq!(
        group_state(&["up".to_string(), "up".to_string()]),
        "up",
        "all of them up"
    );
    assert_eq!(
        group_state(&["up".to_string(), "down".to_string()]),
        "down",
        "one down is enough"
    );
    assert_eq!(
        group_state(&["up".to_string(), "unknown".to_string()]),
        "unknown",
        "and one we cannot say is not up"
    );
    assert_eq!(
        group_state(&["down".to_string(), "unknown".to_string()]),
        "down",
        "down beats what we cannot say"
    );
}

/// **A down answer is a down address** — the ordinary case still works.
#[test]
fn a_down_answer_is_a_down_address() {
    let now = chrono::Utc::now().naive_utc();
    let state = TargetState::of(&[check(STATUS_DOWN, now)], 60);
    assert_eq!(state.state, "down");
    assert_eq!(state.down.len(), 1);
}

/// **A run of down and the up that ended it** is one event.
#[test]
fn a_run_of_down_is_one_event() {
    let now = chrono::Utc::now().naive_utc();
    let rows = vec![
        check(STATUS_UP, now - chrono::Duration::minutes(10)),
        check(STATUS_DOWN, now - chrono::Duration::minutes(5)),
        check(STATUS_DOWN, now - chrono::Duration::minutes(4)),
        check(STATUS_UP, now - chrono::Duration::minutes(3)),
    ];
    let incidents = sumimi::service::uptime::incidents_of(&rows);
    assert_eq!(incidents.len(), 1, "one event");
    let incident = &incidents[0];
    assert_eq!(incident.checks, 2, "the two down rows");
    assert_eq!(
        incident.duration_secs, 120,
        "from the first down to the up that ended it"
    );
    assert!(!incident.is_open(), "and it is closed");
}

/// **An event that is going on** has no end yet.
#[test]
fn an_event_that_is_going_on_has_no_end() {
    let now = chrono::Utc::now().naive_utc();
    let rows = vec![
        check(STATUS_DOWN, now - chrono::Duration::minutes(2)),
        check(STATUS_DOWN, now - chrono::Duration::minutes(1)),
    ];
    let incidents = sumimi::service::uptime::incidents_of(&rows);
    assert_eq!(incidents.len(), 1);
    assert!(incidents[0].is_open(), "it is still going");
    assert_eq!(incidents[0].checks, 2);
}

/// **A pending row is not a verdict** — it neither opens nor closes an event.
#[test]
fn a_pending_row_does_not_open_or_close_an_event() {
    let now = chrono::Utc::now().naive_utc();
    let mut pending = check(STATUS_PENDING, now - chrono::Duration::minutes(2));
    pending.is_final = false;
    let rows = vec![
        check(STATUS_DOWN, now - chrono::Duration::minutes(3)),
        pending,
        check(STATUS_UP, now - chrono::Duration::minutes(1)),
    ];
    let incidents = sumimi::service::uptime::incidents_of(&rows);
    assert_eq!(incidents.len(), 1, "one event");
    assert_eq!(incidents[0].checks, 1, "the down row is the event");
    assert!(!incidents[0].is_open(), "and the up ended it");
}

/// **We could not say** — the event stays open, because we do not know that
/// the site came back.
#[test]
fn we_could_not_say_does_not_close_an_event() {
    let now = chrono::Utc::now().naive_utc();
    let rows = vec![
        check(STATUS_DOWN, now - chrono::Duration::minutes(3)),
        check(STATUS_UNKNOWN, now - chrono::Duration::minutes(2)),
    ];
    let incidents = sumimi::service::uptime::incidents_of(&rows);
    assert_eq!(incidents.len(), 1);
    assert!(
        incidents[0].is_open(),
        "we do not know that it came back"
    );
}
