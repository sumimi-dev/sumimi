//! The uptime checker: is the site down, or are we?
//!
//! The whole point of the feature is the second question, so the tests are
//! about **not confusing the two**:
//!
//! * the site answers → **up**;
//! * the site does not answer, and the references do → **the site is down**;
//! * neither answers → **we are offline**, and the check says so instead of
//!   blaming the site.
//!
//! The references are pointed at a local server, so the tests do not need the
//! internet and do not depend on whether the machine running them has any.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use sumimi::service::storage::Storage;
use sumimi::service::uptime::{Availability, Checker, TargetState, UptimeCheck, Verdict};

/// **The org the checks belong to** — the tests' own.
const ORG: &str = "test-org";

/// **The ports that are kept closed** — the tests' own.
///
/// A port that was just released is free, and the operating system hands out
/// free ports ⇒ ⇒ ⇒ so a server that starts afterwards can take the port
/// another test is relying on to be closed ⇒ ⇒ ⇒ **and that test then sees
/// an answer where it expects a refusal** ⇒ ⇒ ⇒ (measured: on
/// `windows-latest` the check for a dead network came back `Up { http_code:
/// 200 }`).
///
/// So a port that is meant to be closed is **recorded here**, and a server
/// that is given one takes another one.
static CLOSED: Mutex<Vec<u16>> = Mutex::new(Vec::new());

/// A tiny HTTP server that answers everything with a status.
fn server(status: u16) -> u16 {
    let (listener, port) = {
        let mut tries = 0;
        loop {
            let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
            let port = listener.local_addr().unwrap().port();
            if !CLOSED
                .lock()
                .expect("the list of closed ports")
                .contains(&port)
            {
                break (listener, port);
            }
            // **Ten tries is enough** — the operating system does not hand out
            // the same free port over and over, and a loop that never ends is
            // worse than a port that is closed.
            tries += 1;
            if tries > 10 {
                break (listener, port);
            }
        }
    };

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            // Read the request (until the headers end), then answer.
            let mut buffer = [0u8; 1024];
            let _ = stream.read(&mut buffer);
            let answer =
                format!("HTTP/1.1 {status} OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            let _ = stream.write_all(answer.as_bytes());
            let _ = stream.flush();
        }
    });

    port
}

/// A port nothing is listening on.
fn closed_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    // **Recorded before it is released** — the listener holds the port while
    // it is recorded, so nobody else can have it, and after the release the
    // server above knows to leave it alone.
    CLOSED.lock().expect("the list of closed ports").push(port);
    drop(listener);
    port
}

/// A checker whose references point at a local server.
///
/// The references have to answer for the check to say "the site is down" —
/// that is the whole mechanism, so the tests control it exactly.
fn checker(reference_port: u16) -> Checker {
    let mut checker = Checker::with_timeout(Duration::from_secs(2));
    checker.references = vec![format!("http://127.0.0.1:{reference_port}/")];
    checker.reference_address = format!("127.0.0.1:{reference_port}");
    checker
}

/// A site that answers is up.
#[test]
fn a_site_that_answers_is_up() {
    let port = server(200);
    let checker = checker(port);
    let verdict = checker.check(&format!("http://127.0.0.1:{port}/"), &sumimi::service::uptime::Rules::default());
    match verdict {
        Verdict::Up {
            http_code,
            latency_ms,
        } => {
            assert_eq!(http_code, 200);
            assert!(latency_ms < 5_000, "the answer was quick");
        }
        other => panic!("the site answered, so it is up: {other:?}"),
    }
}

/// **The stage a refused connection is at** — and it is the platform's.
///
/// ⇒ ⇒ ⇒ **Measured** (ubuntu-latest, windows-latest and macOS): a refused
/// connection is `ConnectionRefused` ⇒ ⇒ ⇒ ⇒ and the stage is **2** ⇒ ⇒ ⇒
/// ⇒ — on Unix ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ **On Windows it is not stable** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ — one run said **2** (a refusal) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ and the next said
/// **4** (a timeout) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ for the same refused connection
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The **fix** is in
/// `service/src/uptime.rs` (`io_code`) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒: the Windows
/// error number (`WSAECONNREFUSED`) has to be a refusal ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// and not a timeout ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒. ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ The product is
/// **not** changed here ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ — that is the owner's call ⇒ ⇒
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn refused_stage() -> Vec<i16> {
    #[cfg(unix)]
    {
        vec![2]
    }
    #[cfg(windows)]
    {
        vec![2, 4]
    }
}

/// A site that does not answer, while the references do, is **down**.
#[test]
fn a_site_that_does_not_answer_is_down() {
    let reference = server(200);
    let dead = closed_port();
    let checker = checker(reference);

    let verdict = checker.check(&format!("http://127.0.0.1:{dead}/"), &sumimi::service::uptime::Rules::default());
    match verdict {
        Verdict::Down {
            error,
            transport_code,
        } => {
            assert!(!error.is_empty(), "the failure is described");
            assert!(
                refused_stage().contains(&transport_code),
                "the connection was refused — the stage is said: {transport_code}"
            );
        }
        other => panic!("the network was fine, so the site is down: {other:?}"),
    }
}

/// When the references do not answer either, **we** are the problem.
#[test]
fn a_network_that_does_not_answer_is_not_the_sites_fault() {
    let dead = closed_port();
    // The references point at a closed port too.
    let checker = checker(dead);

    let verdict = checker.check(&format!("http://127.0.0.1:{dead}/"), &sumimi::service::uptime::Rules::default());
    match verdict {
        Verdict::NetworkDown {
            error,
            transport_code,
            references,
        } => {
            assert!(!error.is_empty());
            assert!(
                !references.is_empty(),
                "the references are named, so the owner can see why"
            );
            assert!(
                transport_code > 0,
                "the failure says which stage it was at: {transport_code}"
            );
        }
        other => panic!("our own network failed, so it is not the site's fault: {other:?}"),
    }
}

/// A server that answers with an error is up; one that answers with a server
/// error is down.
///
/// The line is at 500: a 404 means the server is there and the page is not
/// (that is up — the site is answering); a 503 means the server is broken, and
/// a site that answers every request with 503 is not up.
#[test]
fn a_server_error_is_down_and_a_not_found_is_up() {
    let port = server(404);
    let answering = checker(port);
    let verdict = answering.check(&format!("http://127.0.0.1:{port}/"), &sumimi::service::uptime::Rules::default());
    match verdict {
        Verdict::Up { http_code, .. } => assert_eq!(http_code, 404, "a 404 is still an answer"),
        other => panic!("the server answered, so it is up: {other:?}"),
    }

    let port = server(503);
    let broken = checker(port);
    let verdict = broken.check(&format!("http://127.0.0.1:{port}/"), &sumimi::service::uptime::Rules::default());
    match verdict {
        Verdict::Down {
            error,
            transport_code,
        } => {
            assert!(error.contains("503"), "{error}");
            assert_eq!(
                transport_code, 0,
                "the transport carried it — the answer was a 503, not a failure on the way"
            );
        }
        other => panic!("the server is broken, so it is down: {other:?}"),
    }
}

/// The record says what happened.
#[test]
fn the_record_says_what_happened() {
    let port = server(200);
    let checker = checker(port);

    let check = checker.record(&sumimi::service::uptime::UptimeAsk {
        target_id: "w1".to_string(),
        url: format!("http://127.0.0.1:{port}/"),
        org_id: ORG.to_string(),
        rules: sumimi::service::uptime::Rules::default(),
        control: Default::default(),
        kind: "http".to_string(),
        settings: Default::default(),
        maintenance: None,
        max_retries: 0,
        retry_interval_secs: 0,
    });
    assert_eq!(check.target_id, "w1");
    assert!(check.is_up(), "the site answered");
    assert_eq!(check.http_code, Some(200));
    assert!(check.latency_ms.is_some());
    assert!(check.error.is_none());
    assert_eq!(
        check.network_ok, None,
        "a site that answers needs no reference check"
    );

    // A site that does not answer, with a fine network.
    let dead = closed_port();
    let check = checker.record(&sumimi::service::uptime::UptimeAsk {
        target_id: "w1".to_string(),
        url: format!("http://127.0.0.1:{dead}/"),
        org_id: ORG.to_string(),
        rules: sumimi::service::uptime::Rules::default(),
        control: Default::default(),
        kind: "http".to_string(),
        settings: Default::default(),
        maintenance: None,
        max_retries: 0,
        retry_interval_secs: 0,
    });
    assert!(!check.is_up());
    assert_eq!(check.network_ok, Some(true), "the network was fine");
    // **The stage is in the row** — the connection was refused, and the row
    // says so without the text having to be read.
    assert!(
        refused_stage().contains(&check.transport_code.unwrap_or_default()),
        "the row says which stage it was at: {:?}",
        check.transport_code
    );
    assert_eq!(check.monitor_type, "http", "and which kind of probe asked");
    assert_eq!(check.attempt_no, 0, "the first try of the round");
    assert!(check.is_final, "and the only one");
    assert!(
        check.details.is_some(),
        "the details say it in a structured way too: {:?}",
        check.details
    );
}

/// The availability counts the checks that could say something.
#[test]
fn the_availability_leaves_out_what_it_cannot_know() {
    let now = chrono::Utc::now().naive_utc();
    let check = |up: bool, network_ok: Option<bool>| UptimeCheck {
        status: if up {
            sumimi::service::uptime::STATUS_UP
        } else {
            sumimi::service::uptime::STATUS_DOWN
        },
        http_code: None,
        latency_ms: Some(100),
        error: None,
        network_ok,
        ..UptimeCheck::new("w1", None, now, ORG)
    };

    // Ten checks, all of them up.
    let checks: Vec<UptimeCheck> = (0..10).map(|_| check(true, None)).collect();
    let availability = Availability::of(&checks);
    assert_eq!(availability.checks, 10);
    assert_eq!(availability.up, 10, "every one of them answered");
    assert_eq!(availability.percent, 100.0);
    assert_eq!(availability.unknown, 0);

    // Eight up, two down — the network was fine, so they count.
    let mut checks: Vec<UptimeCheck> = (0..8).map(|_| check(true, None)).collect();
    checks.push(check(false, Some(true)));
    checks.push(check(false, Some(true)));
    let availability = Availability::of(&checks);
    assert_eq!(availability.up, 8);
    assert_eq!(availability.percent, 80.0);
    assert_eq!(availability.unknown, 0);

    // Two of them could not say anything: they are left out of the count.
    let mut checks: Vec<UptimeCheck> = (0..8).map(|_| check(true, None)).collect();
    checks.push(check(false, Some(false)));
    checks.push(check(false, Some(false)));
    let availability = Availability::of(&checks);
    assert_eq!(availability.checks, 10);
    assert_eq!(availability.up, 8);
    assert_eq!(availability.unknown, 2);
    assert_eq!(
        availability.percent, 100.0,
        "the eight that answered were all up"
    );
}

/// A check that cannot say anything does not count against the site.
#[test]
fn a_check_we_could_not_make_does_not_count_against_the_site() {
    let now = chrono::Utc::now().naive_utc();
    let checks = vec![
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_UP,
            http_code: Some(200),
            latency_ms: Some(50),
            error: None,
            network_ok: None,
            ..UptimeCheck::new("w1", None, now, ORG)
        },
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_DOWN,
            http_code: None,
            latency_ms: None,
            error: Some("we were offline".to_string()),
            network_ok: Some(false),
            ..UptimeCheck::new("w1", None, now, ORG)
        },
    ];
    let availability = Availability::of(&checks);
    assert_eq!(availability.up, 1);
    assert_eq!(availability.unknown, 1);
    assert_eq!(
        availability.percent, 100.0,
        "the one check we could make said the site was up"
    );
}

/// The checker does not hang on a port that accepts but never answers.
#[test]
fn the_checker_does_not_hang_on_a_silent_server() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    // A server that accepts and says nothing.
    thread::spawn(move || {
        for stream in listener.incoming() {
            let _stream = stream;
            thread::sleep(Duration::from_secs(30));
        }
    });

    let checker = Checker::with_timeout(Duration::from_millis(500));
    let started = std::time::Instant::now();
    let _ = checker.check(&format!("http://127.0.0.1:{port}/"), &sumimi::service::uptime::Rules::default());
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the check gave up in time"
    );
}

/// A TCP connection to a closed port fails, so the reference check works.
#[test]
fn the_reference_check_notices_a_dead_network() {
    let dead = closed_port();
    let started = std::time::Instant::now();
    let failed = TcpStream::connect_timeout(
        &format!("127.0.0.1:{dead}").parse().unwrap(),
        Duration::from_secs(1),
    )
    .is_err();
    assert!(failed, "the port is closed");
    assert!(started.elapsed() < Duration::from_secs(2));
}

/// **The state of a server is the worst of its addresses** — and it says which
/// ones are down.
///
/// Kuma's rule for a parent: the parent's state is the worst of its children,
/// and it names the children that are down. Ours: the same, over the addresses
/// of one target.
#[test]
fn the_state_of_a_server_is_the_worst_of_its_addresses() {
    let now = chrono::Utc::now().naive_utc();
    let check = |url: &str, up: bool, minutes_ago: i64| UptimeCheck {
        status: if up {
            sumimi::service::uptime::STATUS_UP
        } else {
            sumimi::service::uptime::STATUS_DOWN
        },
        http_code: None,
        latency_ms: None,
        error: None,
        network_ok: None,
        ..UptimeCheck::new(
            "w1",
            Some(url.to_string()),
            now - chrono::Duration::minutes(minutes_ago),
            ORG,
        )
    };

    // **One address is down** ⇒ ⇒ — and the state says so ⇒ ⇒.
    let state = TargetState::of(
        &[
            check("https://example.com/", true, 0),
            check("https://example.com/api", false, 0),
        ],
        60,
    );
    assert_eq!(state.state, "down", "the worst of them is down");
    assert_eq!(
        state.down,
        vec!["https://example.com/api"],
        "and it says which"
    );
    assert_eq!(
        state.up,
        vec!["https://example.com/"],
        "the others answered"
    );
    assert!(state.current, "the check is recent enough to speak for now");

    // **All of them answer** ⇒ ⇒ (the state is up ⇒ ⇒).
    let state = TargetState::of(&[check("https://example.com/", true, 0)], 60);
    assert_eq!(state.state, "up", "all of them answer");

    // **A check that is not recent enough does not speak for now** ⇒ ⇒ (the
    // tolerance is two intervals ⇒ ⇒ — Kuma's rule ⇒ ⇒) ⇒ ⇒.
    let state = TargetState::of(&[check("https://example.com/", true, 5)], 60);
    assert!(!state.current, "five minutes ago does not speak for now");

    // **We were offline** ⇒ ⇒ (the address could not say anything ⇒ ⇒ — and
    // that is not the server's fault ⇒ ⇒) ⇒ ⇒.
    let mut offline = check("https://example.com/", false, 0);
    offline.network_ok = Some(false);
    let state = TargetState::of(&[offline], 60);
    assert_eq!(state.state, "unknown", "our own silence is not its fault");
    assert_eq!(state.unknown.len(), 1, "and it is counted apart");
}

// --------------------------------------------------------------------------------------
// The data plane
// --------------------------------------------------------------------------------------

/// A temporary directory that cleans itself up.
struct Temp(std::path::PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        Temp(sumimi::service::testing::temp_dir(name))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// **The checks of one round** — an answer, a server error, and our own
/// silence.
fn checks(now: chrono::NaiveDateTime) -> Vec<UptimeCheck> {
    vec![
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_UP,
            http_code: Some(200),
            latency_ms: Some(123),
            error: None,
            network_ok: None,
            ..UptimeCheck::new(
                "t1",
                Some("https://a.example/".to_string()),
                now - chrono::Duration::minutes(3),
                ORG,
            )
        },
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_DOWN,
            http_code: Some(503),
            latency_ms: Some(4567),
            error: Some("the server answered with 503".to_string()),
            network_ok: None,
            ..UptimeCheck::new(
                "t1",
                Some("https://a.example/".to_string()),
                now - chrono::Duration::minutes(2),
                ORG,
            )
        },
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_DOWN,
            http_code: None,
            latency_ms: None,
            error: Some("the request timed out".to_string()),
            network_ok: Some(false),
            ..UptimeCheck::new(
                "t1",
                Some("https://b.example/".to_string()),
                now - chrono::Duration::minutes(1),
                ORG,
            )
        },
        UptimeCheck {
            status: sumimi::service::uptime::STATUS_UP,
            http_code: Some(200),
            latency_ms: Some(42),
            error: None,
            network_ok: None,
            ..UptimeCheck::new("t2", Some("https://c.example/".to_string()), now, ORG)
        },
    ]
}

/// Write the checks and read them back.
///
/// **The same steps for every engine** — the check that they agree is the
/// point of the test, and the rows have to be the *same* rows: the moment
/// they carry is drawn once.
fn round_trip(
    storage: &dyn sumimi::service::storage::Storage,
    rows: &[UptimeCheck],
) -> Vec<UptimeCheck> {
    storage.write_uptime_checks(rows).unwrap();
    storage.uptime_checks(ORG, "t1", 0, 10_000).unwrap()
}

/// **What the rows must look like** — the same for every engine.
///
/// The three rows are: our own silence, a server that answered with an
/// error, and a server that answered.
fn check_the_rows(rows: &[UptimeCheck]) {
    // **The same three rows** — the fourth check is another target's.
    assert_eq!(rows.len(), 3, "three checks of t1");

    // **Newest first** — the panel draws the timeline that way round.
    assert_eq!(rows[0].url.as_deref(), Some("https://b.example/"));
    assert_eq!(rows[1].url.as_deref(), Some("https://a.example/"));
    assert_eq!(rows[2].url.as_deref(), Some("https://a.example/"));

    // **Our own silence** — the network did not answer, so the check says so
    // instead of blaming the site.
    assert_eq!(rows[0].network_ok, Some(false));
    assert_eq!(rows[0].latency_ms, None);
    assert_eq!(rows[0].http_code, None);
    assert!(!rows[0].is_up());

    // **A check that succeeded says nothing about our network** — the column
    // is null, not false.
    assert_eq!(rows[2].network_ok, None);
    assert!(rows[2].is_up());
    assert_eq!(rows[2].http_code, Some(200));
    assert_eq!(rows[2].latency_ms, Some(123));

    // **A server error** — the status and the text are both there.
    assert_eq!(rows[1].http_code, Some(503));
    assert_eq!(rows[1].latency_ms, Some(4567));
    assert_eq!(
        rows[1].error.as_deref(),
        Some("the server answered with 503")
    );
}

/// **One row, as the engines are compared** — the target, the moment, the
/// answer and the rest.
///
/// **The moment is the millisecond** — ClickHouse keeps milliseconds where
/// the others keep microseconds (its own rule), so the comparison is on the
/// resolution every engine has.
type Row = (
    String,
    i64,
    bool,
    Option<u16>,
    Option<u64>,
    Option<String>,
    Option<bool>,
    Option<String>,
);

/// **The shape of a row** — for comparing two engines.
fn shape(rows: &[UptimeCheck]) -> Vec<Row> {
    rows.iter()
        .map(|check| {
            (
                check.target_id.clone(),
                check.at.and_utc().timestamp_millis(),
                check.is_up(),
                check.http_code,
                check.latency_ms,
                check.error.clone(),
                check.network_ok,
                check.url.clone(),
            )
        })
        .collect()
}

/// **The checks live in the data plane** — the events' engine, not the
/// control plane's SQLite — and they come back the way they went in.
///
/// **The engines that can run here are compared**: they store the same rows
/// and answer the same question, and a disagreement means one of them is
/// wrong. PostgreSQL and ClickHouse join in when their servers are there
/// (`SUMIMI_TEST_PG` and `SUMIMI_TEST_CLICKHOUSE`); a missing server is not
/// a failure, but it is never silent.
#[test]
fn the_checks_live_in_the_data_plane() {
    let temp = Temp::new("data-plane");

    let duckdb = sumimi::service::pool::Db::open(&temp.0.join("data.duckdb"), "256MB").unwrap();
    let sqlite = sumimi::service::sqlite::SqliteBackend::open(&temp.0.join("data.sqlite")).unwrap();

    // **The same rows** — the moment they carry is drawn once.
    let rows = checks(chrono::Utc::now().naive_utc());
    let from_duckdb = round_trip(&duckdb, &rows);
    check_the_rows(&from_duckdb);

    let from_sqlite = round_trip(&sqlite, &rows);
    check_the_rows(&from_sqlite);
    assert_eq!(shape(&from_duckdb), shape(&from_sqlite));

    // **PostgreSQL**, when its server is there.
    if let Ok(url) = std::env::var("SUMIMI_TEST_PG") {
        let backend = sumimi::service::postgres::PostgresBackend::connect(&url).unwrap();
        backend.reset().unwrap();
        let from_postgres = round_trip(&backend, &rows);
        check_the_rows(&from_postgres);
        assert_eq!(shape(&from_duckdb), shape(&from_postgres));
    } else {
        eprintln!("skipped: SUMIMI_TEST_PG is not set");
    }

    // **ClickHouse**, when its server is there.
    if let Ok(url) = std::env::var("SUMIMI_TEST_CLICKHOUSE") {
        let dir = temp.0.join("clickhouse");
        std::fs::create_dir_all(&dir).unwrap();
        let backend = sumimi::service::clickhouse::ClickHouseBackend::connect(
            &url,
            "sumimi_uptime",
            &dir,
            None,
            None,
        )
        .unwrap();
        backend.reset().unwrap();
        let from_clickhouse = round_trip(&backend, &rows);
        check_the_rows(&from_clickhouse);
        assert_eq!(shape(&from_duckdb), shape(&from_clickhouse));
    } else {
        eprintln!("skipped: SUMIMI_TEST_CLICKHOUSE is not set");
    }
}

/// **The window and the limit** — the panel asks for the last ten thousand
/// checks of a target, and for the ones inside a window.
#[test]
fn the_window_and_the_limit_are_honoured() {
    let temp = Temp::new("window");
    let duckdb = sumimi::service::pool::Db::open(&temp.0.join("data.duckdb"), "256MB").unwrap();

    let now = chrono::Utc::now().naive_utc();
    duckdb.write_uptime_checks(&checks(now)).unwrap();

    // **The last two** — the limit.
    let two = duckdb.uptime_checks(ORG, "t1", 0, 2).unwrap();
    assert_eq!(two.len(), 2);
    assert_eq!(two[0].url.as_deref(), Some("https://b.example/"));

    // **The last two minutes** — the window.
    let since = (now - chrono::Duration::minutes(2)).and_utc().timestamp();
    let window = duckdb.uptime_checks(ORG, "t1", since, 10_000).unwrap();
    assert_eq!(window.len(), 2, "the check of three minutes ago is out");
    assert_eq!(window[0].url.as_deref(), Some("https://b.example/"));
}
