//! **The maintenance windows** — the six strategies, and when each one is
//! open.
//!
//! A window is when a target is **not judged**: the status is maintenance,
//! which is neither a failure nor an answer.

use sumimi::service::uptime::UptimeMaintenance;

/// A moment — the tests' own clock.
fn at(text: &str) -> chrono::NaiveDateTime {
    chrono::NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M:%S").expect("a moment")
}

/// A window with a strategy and the fields it needs.
fn window(strategy: &str) -> UptimeMaintenance {
    UptimeMaintenance {
        id: "w1".to_string(),
        title: "The work".to_string(),
        active: true,
        strategy: strategy.to_string(),
        ..Default::default()
    }
}

/// **One time** — between the two days.
#[test]
fn a_single_window_is_open_between_its_days() {
    let mut window = window("single");
    window.start_date = Some(at("2026-12-01 00:00:00").date());
    window.end_date = Some(at("2026-12-03 00:00:00").date());

    assert!(window.covers(at("2026-12-01 12:00:00")), "the first day");
    assert!(window.covers(at("2026-12-03 12:00:00")), "the last day");
    assert!(!window.covers(at("2026-11-30 12:00:00")), "before it");
    assert!(!window.covers(at("2026-12-04 12:00:00")), "after it");
}

/// **By hand** — while it is switched on.
#[test]
fn a_manual_window_is_open_while_it_is_switched_on() {
    let mut window = window("manual");
    assert!(window.covers(at("2026-12-01 12:00:00")), "it is on");

    window.active = false;
    assert!(!window.covers(at("2026-12-01 12:00:00")), "it is off");
}

/// **A cron** — on its turns, for the duration.
#[test]
fn a_cron_window_is_open_on_its_turns() {
    let mut window = window("cron");
    window.cron = "30 2 * * *".to_string();
    window.duration = 60;

    assert!(
        window.covers(at("2026-12-01 02:30:00")),
        "the turn itself"
    );
    assert!(
        window.covers(at("2026-12-01 03:00:00")),
        "and the hour it lasts"
    );
    assert!(
        !window.covers(at("2026-12-01 05:00:00")),
        "but not later than the duration"
    );
    assert!(
        !window.covers(at("2026-12-01 02:00:00")),
        "and not before the turn"
    );
}

/// **Every N days** — between the times.
#[test]
fn an_interval_window_is_open_every_n_days() {
    let mut window = window("recurring-interval");
    window.start_date = Some(at("2026-12-01 00:00:00").date());
    window.interval_day = 3;
    window.start_time = "22:00".to_string();
    window.end_time = "23:00".to_string();

    assert!(
        window.covers(at("2026-12-01 22:30:00")),
        "the first day"
    );
    assert!(
        window.covers(at("2026-12-04 22:30:00")),
        "three days later"
    );
    assert!(
        !window.covers(at("2026-12-02 22:30:00")),
        "not the day between"
    );
    assert!(
        !window.covers(at("2026-12-01 12:00:00")),
        "and not outside the times"
    );
}

/// **On the weekdays** — between the times.
#[test]
fn a_weekday_window_is_open_on_its_days() {
    let mut window = window("recurring-weekday");
    window.weekdays = vec!["mon".to_string(), "wed".to_string()];
    window.start_time = "09:00".to_string();
    window.end_time = "17:00".to_string();

    // **2026-12-01 is a Tuesday** — so the Monday is the 7th.
    assert!(window.covers(at("2026-12-07 10:00:00")), "the Monday");
    assert!(window.covers(at("2026-12-09 10:00:00")), "the Wednesday");
    assert!(!window.covers(at("2026-12-08 10:00:00")), "not the Tuesday");
}

/// **On the days of the month** — between the times.
#[test]
fn a_day_of_the_month_window_is_open_on_its_days() {
    let mut window = window("recurring-day-of-month");
    window.days_of_month = vec![1, 15];
    window.start_time = "09:00".to_string();
    window.end_time = "17:00".to_string();

    assert!(window.covers(at("2026-12-01 10:00:00")), "the first");
    assert!(window.covers(at("2026-12-15 10:00:00")), "the fifteenth");
    assert!(!window.covers(at("2026-12-02 10:00:00")), "not the second");
}
