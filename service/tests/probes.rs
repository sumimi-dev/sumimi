//! The probes: the kind of monitor decides how the target is asked.
//!
//! A target that came across from Kuma as a port is asked over TCP, a name
//! over DNS, a page over HTTP — and a kind we have no probe for says so
//! instead of asking over HTTP and reporting the wrong thing.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sumimi_service::uptime::{probe_for, Checker, Verdict, STATUS_UNKNOWN};

/// **The org the checks belong to** — the tests' own.
const ORG: &str = "test-org";

/// A tiny HTTP server that answers everything with a status.
fn server(status: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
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

/// A checker whose references point at a local server, so a failure is the
/// site's and not ours.
fn checker(reference_port: u16) -> Checker {
    let mut checker = Checker::with_timeout(Duration::from_secs(2));
    checker.references = vec![format!("http://127.0.0.1:{reference_port}/")];
    checker.reference_address = format!("127.0.0.1:{reference_port}");
    checker
}

/// **The port that is open** is up.
#[test]
fn a_tcp_port_that_is_open_is_up() {
    let reference = server(200);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();

    let verdict = checker(reference).check_kind("tcp", &format!("127.0.0.1:{port}"), &Default::default());
    assert!(verdict.is_up(), "the port is open: {verdict:?}");
}

/// **The port that is closed** is down, and the row says which stage.
#[test]
fn a_tcp_port_that_is_closed_is_down() {
    let reference = server(200);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    drop(listener);

    let verdict = checker(reference).check_kind("tcp", &format!("127.0.0.1:{port}"), &Default::default());
    match verdict {
        Verdict::Down { error, transport_code } => {
            assert!(error.contains("did not open"), "and it says why: {error}");
            assert_eq!(transport_code, 2, "the connection was refused");
        }
        other => panic!("the closed port should be down: {other:?}"),
    }
}

/// **The name that resolves** is up.
#[test]
fn a_name_that_resolves_is_up() {
    let reference = server(200);
    let verdict = checker(reference).check_kind("dns", "localhost", &Default::default());
    assert!(verdict.is_up(), "the name resolves: {verdict:?}");
}

/// **The kind we have no probe for** says so — it is not asked over HTTP and
/// reported as if it had been.
#[test]
fn a_kind_without_a_probe_says_so() {
    let reference = server(200);
    let verdict = checker(reference).check_kind("postgres", "postgres://db", &Default::default());
    match verdict {
        Verdict::Unknown { error } => {
            assert!(error.contains("postgres"), "and it names the probe: {error}");
        }
        other => panic!("a kind without a probe cannot be told: {other:?}"),
    }

    // **And the row says the same** — the fifth state is for this.
    let check = checker(reference).record(&sumimi_service::uptime::UptimeAsk {
        target_id: "t1".to_string(),
        url: "postgres://db".to_string(),
        org_id: ORG.to_string(),
        rules: Default::default(),
        control: Default::default(),
        kind: "postgres".to_string(),
        max_retries: 0,
        retry_interval_secs: 0,
    });
    assert_eq!(check.status, STATUS_UNKNOWN, "nothing can be said about it");
    assert!(
        check.error.as_deref().unwrap_or_default().contains("postgres"),
        "and the row says why"
    );
}

/// **The kind is in the row** — the history says what was asked.
#[test]
fn the_kind_is_in_the_row() {
    let reference = server(200);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();

    let check = checker(reference).record(&sumimi_service::uptime::UptimeAsk {
        target_id: "t1".to_string(),
        url: format!("127.0.0.1:{port}"),
        org_id: ORG.to_string(),
        rules: Default::default(),
        control: Default::default(),
        kind: "tcp".to_string(),
        max_retries: 0,
        retry_interval_secs: 0,
    });
    assert_eq!(check.monitor_type, "tcp", "the row says which probe asked");
    assert!(check.is_up(), "and the port was open");
}

/// **Kuma's `port` monitor** is our `tcp` — it is asked over TCP.
#[test]
fn a_kuma_port_monitor_is_asked_over_tcp() {
    let reference = server(200);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();

    assert!(probe_for("port").is_some(), "the kind Kuma writes is the kind we know");
    assert!(probe_for("tcp").is_some(), "and so is ours");
    assert!(probe_for("postgres").is_none(), "and one we do not have is not there");

    let verdict = checker(reference).check_kind("port", &format!("127.0.0.1:{port}"), &Default::default());
    assert!(verdict.is_up(), "the port is open: {verdict:?}");
}

/// **The target's own timeout** — Kuma's `timeout` — is the one that is used.
/// It was stored and never read, so every monitor was asked with the
/// instance's.
#[test]
fn the_targets_own_timeout_is_the_one_that_is_used() {
    let target = |timeout_secs: i64| sumimi_service::uptime::UptimeTarget {
        id: "t1".to_string(),
        name: "The server".to_string(),
        url: "https://a.example/".to_string(),
        created_at: chrono::Utc::now().naive_utc(),
        org_id: ORG.to_string(),
        monitor_type: "http".to_string(),
        interval_secs: 60,
        timeout_secs,
        max_retries: 0,
        retry_interval_secs: 0,
        rules: String::new(),
        tags: String::new(),
        parent_id: String::new(),
    };

    let instance = Duration::from_secs(10);
    assert_eq!(
        sumimi_service::uptime::timeout_of(&target(3), instance),
        Duration::from_secs(3),
        "the monitor's own timeout wins"
    );
    assert_eq!(
        sumimi_service::uptime::timeout_of(&target(0), instance),
        instance,
        "and the instance's is used when the monitor does not say"
    );
}
