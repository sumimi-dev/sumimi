//! The gRPC receiver — **the standard's own answers**.
//!
//! ⇒ ⇒ **The transport had no test** ⇒ ⇒ — it was written and never tried
//! ⇒ ⇒ ⇒ — and the standard says what the answers have to be ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **The status is in the trailers** ⇒ ⇒ — and the message is the body
//! ⇒ ⇒ ⇒ — and a failed call says why ⇒ ⇒ ⇒.

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use tower::ServiceExt;


/// **The moment the data is at** — nanoseconds.
const T0: i64 = 1_794_000_000_000_000_000;

// --------------------------------------------------------------------------------------
// The protobuf, written by hand
// --------------------------------------------------------------------------------------

/// **A whole number, as the protobuf writes it.**
fn varint(value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    let mut value = value;
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            break;
        }
        out.push(byte | 0x80);
    }
    out
}

/// **A field that holds bytes.**
fn bytes_field(number: u32, value: &[u8]) -> Vec<u8> {
    let mut out = varint(((number as u64) << 3) | 2);
    out.extend_from_slice(&varint(value.len() as u64));
    out.extend_from_slice(value);
    out
}

/// **A field that holds a whole number.**
fn varint_field(number: u32, value: u64) -> Vec<u8> {
    let mut out = varint((number as u64) << 3);
    out.extend_from_slice(&varint(value));
    out
}

/// **A field that holds a fixed 64-bit number** — the moments.
fn fixed64_field(number: u32, value: u64) -> Vec<u8> {
    let mut out = varint(((number as u64) << 3) | 1);
    out.extend_from_slice(&value.to_le_bytes());
    out
}

/// **One request of logs** — the protobuf the standard's collector sends.
fn logs_request(service: &str, body: &str) -> Vec<u8> {
    let attribute = bytes_field(
        1,
        &[
            bytes_field(1, service.as_bytes()),
            bytes_field(2, &bytes_field(1, body.as_bytes())),
        ]
        .concat(),
    );
    let resource = bytes_field(1, &attribute);
    let scope = bytes_field(1, &bytes_field(1, b"sumimi"));
    let record = [
        fixed64_field(1, T0 as u64),
        varint_field(2, 9),
        bytes_field(5, &bytes_field(1, body.as_bytes())),
    ]
    .concat();
    let scope_logs = bytes_field(2, &scope) ;
    let scope_logs = [scope_logs, bytes_field(2, &record)].concat();
    let resource_logs = [bytes_field(1, &resource), bytes_field(2, &scope_logs)].concat();
    bytes_field(1, &resource_logs)
}

/// **A gRPC frame** — the flag, the length, and the message.
fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8];
    out.extend_from_slice(&(message.len() as u32).to_be_bytes());
    out.extend_from_slice(message);
    out
}

/// **A gRPC frame that is compressed** ⇒ ⇒ — the flag says so ⇒ ⇒ ⇒ — and
/// gRPC compresses with gzip ⇒ ⇒ ⇒.
fn framed_gzip(message: &[u8]) -> Vec<u8> {
    use std::io::Write;
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(message).unwrap();
    let packed = encoder.finish().unwrap();
    let mut out = vec![1u8];
    out.extend_from_slice(&(packed.len() as u32).to_be_bytes());
    out.extend_from_slice(&packed);
    out
}

// --------------------------------------------------------------------------------------
// The app
// --------------------------------------------------------------------------------------

/// **The app** — and the limit of the body it takes.
async fn app(name: &str, limit: usize) -> (axum::Router, String) {
    // **Every test has a directory of its own** ⇒ ⇒ — the tests run at the
    // same time ⇒ ⇒ ⇒ — and one of them must not take the other's away ⇒ ⇒
    // ⇒.
    let dir = std::env::temp_dir().join(format!(
        "sumimi-otel-grpc-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sumimi.duckdb");
    let db = std::sync::Arc::new(sumimi::service::pool::Db::open(&path, "256MB").unwrap());

    let mut config = sumimi::service::config::Config::from_env_and_flags(
        sumimi::service::config::Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = "test-secret".to_string();
    config.max_body_bytes = limit;

    let (writer, _handle) = sumimi::service::writer::Writer::spawn(
        db.clone(),
        std::time::Duration::from_millis(200),
        1000,
    );
    let _guard = WriterGuard(writer.clone());
    let instance = std::sync::Arc::new(
        sumimi::service::instance::SqliteInstance::open_in_memory().unwrap(),
    );
    instance.set_password("admin", "hash").unwrap();
    sumimi::service::server::ensure_default_org(db.as_ref(), instance.as_ref(), "admin").unwrap();

    let state = sumimi::service::api::AppState::new(
        db.clone(),
        instance.clone(),
        writer.clone(),
        std::sync::Arc::new(config),
        std::sync::Arc::new("test-secret".to_string()),
    );
    let token = sumimi::service::auth::issue_token("test-secret", "user-1", "admin", "admin").unwrap();
    (sumimi::service::api::router(state), token)
}

/// **The writer stops when the guard is dropped** ⇒ ⇒ — and the guard is
/// dropped when the test ends, or when it fails ⇒ ⇒ ⇒.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// **The frames of a gRPC answer** — the message and the trailers.
async fn grpc_frames(response: axum::response::Response) -> (Vec<u8>, Option<HeaderMap>) {
    let mut body = response.into_body();
    let mut data = Vec::new();
    let mut trailers: Option<HeaderMap> = None;
    while let Some(frame) = body.frame().await {
        let frame = frame.expect("the frame is there");
        if let Some(trailers_of_the_frame) = frame.trailers_ref() {
            trailers = Some((*trailers_of_the_frame).clone());
        } else if let Some(chunk) = frame.data_ref() {
            data.extend_from_slice(chunk);
        }
    }
    (data, trailers)
}

// --------------------------------------------------------------------------------------
// The checks
// --------------------------------------------------------------------------------------

/// **The gRPC receiver takes the export** — and its answer is the standard's.
#[tokio::test(flavor = "multi_thread")]
async fn the_grpc_receiver_takes_the_export() {
    let (app, token) = app("takes_the_export", 1_000_000).await;

    let request = Request::builder()
        .method("POST")
        .uri("/opentelemetry.proto.collector.logs.v1.LogsService/Export")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/grpc")
        .body(Body::from(framed(&logs_request("checkout", "a record"))))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let (message, trailers) = grpc_frames(response).await;
    let trailers = trailers.expect("the trailers are there");
    assert_eq!(
        trailers.get("grpc-status").unwrap().to_str().unwrap(),
        "0",
        "the call went through"
    );
    // **The message is the answer** ⇒ ⇒ — and it says how many records were
    // rejected ⇒ ⇒ ⇒ — and none was ⇒ ⇒ ⇒.
    assert_eq!(
        message,
        framed(&[0x0a, 0x00]),
        "the partial success in its frame, and the count is zero"
    );
}

/// **A message that is too large** ⇒ ⇒ — the code is RESOURCE_EXHAUSTED ⇒
/// ⇒ ⇒ — and the standard says so ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_grpc_receiver_says_the_message_is_too_large() {
    let (app, token) = app("too_large", 1_000).await;

    // **A small frame that unpacks into a large message** ⇒ ⇒ — the limit
    // applies to what comes out ⇒ ⇒ ⇒ — and the frame itself is small
    // enough ⇒ ⇒ ⇒.
    let long = "a record that is quite long indeed, and long enough to be \
                packed into more than the limit allows, and it goes on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on and on and on and on and on and \
                on and on and on and on";
    let request = Request::builder()
        .method("POST")
        .uri("/opentelemetry.proto.collector.logs.v1.LogsService/Export")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/grpc")
        .body(Body::from(framed_gzip(&logs_request("checkout", long))))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (_message, trailers) = grpc_frames(response).await;
    let trailers = trailers.expect("the trailers are there");
    assert_eq!(
        trailers.get("grpc-status").unwrap().to_str().unwrap(),
        "8",
        "the code is RESOURCE_EXHAUSTED"
    );
}

/// **The HTTP receiver's failure** ⇒ ⇒ — the body is the standard's Status ⇒
/// ⇒ ⇒ — and the code is the gRPC's own ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_http_receiver_answers_with_a_status() {
    let (app, token) = app("with_a_status", 1_000_000).await;

    // **A payload that is not JSON** ⇒ ⇒ — the answer is the Status ⇒ ⇒ ⇒.
    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from("this is not a payload"))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(answer["code"], serde_json::json!(3), "the code of the Status");
    assert!(
        answer["message"].as_str().unwrap().contains("JSON"),
        "the message says what is wrong: {}",
        answer["message"]
    );

    // **The same, in protobuf** ⇒ ⇒ — the body is the protobuf Status ⇒ ⇒
    // ⇒ — and it says the same code ⇒ ⇒ ⇒.
    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/x-protobuf")
        .body(Body::from(vec![0xff, 0xff, 0xff]))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    // **The Status** ⇒ ⇒ — the code and the message ⇒ ⇒ ⇒ — and the code is
    // the first field, a whole number ⇒ ⇒ ⇒.
    assert_eq!(body[0], 0x08, "the code is the first field");
    assert_eq!(body[1], 3, "and it is the gRPC's own code");
    assert_eq!(body[2], 0x12, "the message is the second field");
}

/// **A body that is too large** ⇒ ⇒ — the status is 413 ⇒ ⇒ ⇒ — and the
/// standard says so ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_http_receiver_says_the_body_is_too_large() {
    let (app, token) = app("body_too_large", 64).await;

    let payload = serde_json::json!({
        "resourceLogs": [{
            "resource": {"attributes": [
                {"key": "service.name", "value": {"stringValue": "checkout"}}
            ]},
            "scopeLogs": [{"scope": {"name": "sumimi"}, "logRecords": [{
                "timeUnixNano": T0.to_string(),
                "severityNumber": 9,
                "body": {"stringValue": "a record that is quite long indeed"}
            }]}],
        }]
    });
    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(serde_json::to_vec(&payload).unwrap()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(
        response.status(),
        StatusCode::PAYLOAD_TOO_LARGE,
        "the body is too large"
    );
}

/// **The export is taken** ⇒ ⇒ — and the answer is the standard's own ⇒ ⇒
/// ⇒ — with the count of the records that were rejected ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_export_is_taken() {
    let (app, token) = app("is_taken", 1_000_000).await;

    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/json")
        .body(Body::from(
            serde_json::json!({
                "resourceLogs": [{
                    "resource": {"attributes": [
                        {"key": "service.name", "value": {"stringValue": "checkout"}}
                    ]},
                    "scopeLogs": [{"scope": {"name": "sumimi"}, "logRecords": [{
                        "timeUnixNano": T0.to_string(),
                        "severityNumber": 9,
                        "body": {"stringValue": "a record"}
                    }]}],
                }]
            })
            .to_string(),
        ))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(
        answer["partialSuccess"].is_object(),
        "the answer is the standard's: {}",
        answer
    );
    assert!(
        answer["partialSuccess"]
            .get("rejected_log_records")
            .is_none(),
        "and the count of the rejected records is zero — which the JSON does
         not write: {}",
        answer["partialSuccess"]
    );
}

/// **The export is taken in protobuf too** ⇒ ⇒ — and the answer is the
/// standard's own ⇒ ⇒ ⇒.
#[tokio::test(flavor = "multi_thread")]
async fn the_export_is_taken_in_protobuf() {
    let (app, token) = app("in_protobuf", 1_000_000).await;

    let request = Request::builder()
        .method("POST")
        .uri("/v1/logs")
        .header("authorization", format!("Bearer {token}"))
        .header("content-type", "application/x-protobuf")
        .body(Body::from(logs_request("checkout", "a record")))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(
        body.to_vec(),
        vec![0x0a, 0x00],
        "the partial success, and the count is zero"
    );
}
