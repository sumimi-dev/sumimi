//! The probes: the kind of monitor decides how the target is asked.
//!
//! A target that came across from Kuma as a port is asked over TCP, a name
//! over DNS, a page over HTTP — and a kind we have no probe for says so
//! instead of asking over HTTP and reporting the wrong thing.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use sumimi::service::uptime::{probe_for, Checker, Verdict, STATUS_UNKNOWN};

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
    let check = checker(reference).record(&sumimi::service::uptime::UptimeAsk {
        target_id: "t1".to_string(),
        url: "postgres://db".to_string(),
        org_id: ORG.to_string(),
        rules: Default::default(),
        control: Default::default(),
        kind: "postgres".to_string(),
        settings: Default::default(),
        maintenance: None,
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

    let check = checker(reference).record(&sumimi::service::uptime::UptimeAsk {
        target_id: "t1".to_string(),
        url: format!("127.0.0.1:{port}"),
        org_id: ORG.to_string(),
        rules: Default::default(),
        control: Default::default(),
        kind: "tcp".to_string(),
        settings: Default::default(),
        maintenance: None,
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

/// **The monitor's own knobs** — the method, the body and the headers are
/// what it asks with.
#[test]
fn the_monitor_asks_with_its_own_knobs() {
    use std::io::{BufRead, BufReader};

    // **A server that says what it was asked.**
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    let port = listener.local_addr().unwrap().port();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let wrote = seen.clone();
    thread::spawn(move || {
        let (stream, _) = listener.accept().expect("a connection");
        let mut reader = BufReader::new(stream.try_clone().expect("the stream"));
        let mut request = String::new();
        let mut length = 0usize;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            if let Some(at) = line.to_lowercase().find("content-length:") {
                length = line[at + 15..].trim().parse().unwrap_or(0);
            }
            request.push_str(&line);
            if line == "\r\n" || line == "\n" {
                break;
            }
        }
        let mut body = vec![0u8; length];
        // **The reader is buffered** — the body is often already in it.
        let _ = reader.read_exact(&mut body);
        request.push_str(&String::from_utf8_lossy(&body));
        *wrote.lock().unwrap() = request;
        let mut stream = stream;
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok",
        );
    });

    // **A monitor that posts a body with a header of its own.**
    let settings = sumimi::service::uptime::Settings {
        method: Some("POST".to_string()),
        body: Some("hello=world".to_string()),
        headers: Some("X-Probe: yes".to_string()),
        ..Default::default()
    };
    let rules = sumimi::service::uptime::Rules::default();
    let verdict = checker(port).check_kind_with(
        "http",
        &format!("http://127.0.0.1:{port}/"),
        &rules,
        &settings,
    );
    assert!(verdict.is_up(), "the server answered: {verdict:?}");

    let request = seen.lock().unwrap().clone();
    assert!(request.starts_with("POST"), "the method is the monitor's: {request}");
    assert!(
        request.to_lowercase().contains("x-probe: yes"),
        "the header is the monitor's: {request}"
    );
    assert!(request.contains("hello=world"), "and the body: {request}");
}

/// **The target's own timeout** — Kuma's `timeout` — is the one that is used.
/// It was stored and never read, so every monitor was asked with the
/// instance's.
#[test]
fn the_targets_own_timeout_is_the_one_that_is_used() {
    let target = |timeout_secs: i64| sumimi::service::uptime::UptimeTarget {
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
        description: String::new(),
        weight: 2000,
        settings: String::new(),
    };

    let instance = Duration::from_secs(10);
    assert_eq!(
        sumimi::service::uptime::timeout_of(&target(3), instance),
        Duration::from_secs(3),
        "the monitor's own timeout wins"
    );
    assert_eq!(
        sumimi::service::uptime::timeout_of(&target(0), instance),
        instance,
        "and the instance's is used when the monitor does not say"
    );
}
