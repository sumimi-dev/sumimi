//! The multi-tenant model: **two orgs, two accounts, one instance.**
//!
//! The rules are Umami's, because Umami is the migration target: a user who
//! comes from Umami finds the same words and the same answers here.
//!
//! - **The org is the tenant.** The accounts that are its members are the ones
//!   who see its websites.
//! - **The instance's admin is not a key.** The operator runs the machine; the
//!   traffic is the tenant's.
//! - **A website that is not the caller's does not exist for them** — 404, not
//!   403 (403 would say "it is there, it is not yours", which is half an
//!   answer).
//! - **The roles have a rank**: a member may only change or remove somebody
//!   of a lower rank; an owner cannot touch another owner.

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use sumimi::service::api::{self, AppState};
use sumimi::service::config::Config;
use sumimi::service::pool::Db;
use sumimi::service::writer::Writer;
use tower::ServiceExt;

const SECRET: &str = "test-secret";

/// Stops the writer thread when the test ends — even when it panics.
struct WriterGuard(sumimi::service::writer::Writer);

impl Drop for WriterGuard {
    fn drop(&mut self) {
        self.0.shutdown();
    }
}

/// The two accounts and their orgs.
struct Tenants {
    app: axum::Router,
    alice_org: String,
    bob_org: String,
    alice_site: String,
    bob_site: String,
}

/// Build the instance: two accounts, two orgs, one website each.
///
/// **The name is the test's own** — the tests run in parallel, and one
/// directory is one instance.
async fn tenants(name: &str) -> Tenants {
    let dir = std::env::temp_dir().join(format!("sumimi-tenants-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("sumimi.duckdb");
    let db = Arc::new(Db::open(&path, "256MB").unwrap());

    // **One website each** — the facts are not what this test is about.
    for site in ["w-alice", "w-bob"] {
        db.with_write(|conn| {
            conn.execute(
                "INSERT INTO website (id, name, domain, created_at, updated_at, retention_days, region_header)
                 VALUES (?1, ?2, NULL, now(), now(), 0, NULL)",
                duckdb::params![site, site],
            )?;
            Ok::<_, anyhow::Error>(())
        })
        .unwrap();
        db.ensure_site(site).unwrap();
    }

    let mut config = Config::from_env_and_flags(
        sumimi::service::config::Paths::new(Some(dir.clone()), Some(path.clone()), "duckdb"),
        None,
        None,
        None,
        None,
        None,
        None,
    )
    .unwrap();
    config.jwt_secret = SECRET.to_string();

    let (writer, _handle) = Writer::spawn(db.clone(), Duration::from_millis(200), 1000);
    let _guard = WriterGuard(writer.clone());

    let instance = Arc::new(sumimi::service::instance::SqliteInstance::open_in_memory().unwrap());
    instance.set_password("alice", "hash").unwrap();
    instance.set_password("bob", "hash").unwrap();

    // **Two orgs, each with its own owner.**
    let alice_org = instance.create_team("Alice's org").unwrap();
    let bob_org = instance.create_team("Bob's org").unwrap();
    instance
        .add_member(&alice_org.id, "alice", sumimi::service::instance::TEAM_OWNER)
        .unwrap();
    instance
        .add_member(&bob_org.id, "bob", sumimi::service::instance::TEAM_OWNER)
        .unwrap();
    instance.set_website_org("w-alice", &alice_org.id).unwrap();
    instance.set_website_org("w-bob", &bob_org.id).unwrap();

    let state = AppState::new(
        db.clone(),
        instance,
        writer.clone(),
        Arc::new(config),
        Arc::new(SECRET.to_string()),
    );

    Tenants {
        app: api::router(state),
        alice_org: alice_org.id,
        bob_org: bob_org.id,
        alice_site: "w-alice".to_string(),
        bob_site: "w-bob".to_string(),
    }
}

/// Send a request as an account.
async fn call(
    app: &axum::Router,
    who: &str,
    method: &str,
    uri: &str,
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    call_as(app, who, "member", method, uri, body).await
}

/// Send a request as an account with a given instance role.
async fn call_as(
    app: &axum::Router,
    who: &str,
    role: &str,
    method: &str,
    uri: &str,
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let token = sumimi::service::auth::issue_token(SECRET, who, who, role).unwrap();
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {token}"));
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, value)
}

/// Send a request with a raw credential — an API key, not a session.
async fn call_with(
    app: &axum::Router,
    credential: &str,
    method: &str,
    uri: &str,
    body: Option<&str>,
) -> (StatusCode, serde_json::Value) {
    let builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("authorization", format!("Bearer {credential}"));
    let request = match body {
        Some(body) => builder
            .header("content-type", "application/json")
            .body(Body::from(body.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = if bytes.is_empty() {
        serde_json::Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null)
    };
    (status, value)
}

/// **An API key is the account's** — it opens the same doors, and no more.
///
/// Umami's rule: the key is the user's, and the permissions are the member's.
#[tokio::test(flavor = "multi_thread")]
async fn an_api_key_opens_the_same_doors() {
    let t = tenants("an_api_key_opens_the_same_doors").await;

    // A key is made for Alice.
    let (status, made) = call(
        &t.app,
        "alice",
        "POST",
        "/api/me/api-keys",
        Some(r#"{"name": "the laptop"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "the key is made");
    let key = made["key"].as_str().expect("the key comes back once").to_string();

    // **It is Alice's** — she sees her website.
    let (status, list) = call_with(&t.app, &key, "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK, "the key opens the door");
    assert_eq!(
        list.as_array().unwrap().len(),
        1,
        "and it sees what she sees: {list}"
    );

    // **And not Bob's.**
    let (status, _) = call_with(
        &t.app,
        &key,
        "GET",
        &format!("/api/websites/{}", t.bob_site),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not his");

    // **The key is listed without itself** — only the prefix.
    let (status, keys) = call(&t.app, "alice", "GET", "/api/me/api-keys", None).await;
    assert_eq!(status, StatusCode::OK);
    let listed = keys["apiKeys"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0]["prefix"].is_string(), "the prefix is there");
    assert!(listed[0].get("key").is_none(), "the key is not");

    // And it is deleted.
    let id = listed[0]["id"].as_str().unwrap().to_string();
    let (status, _) = call(
        &t.app,
        "alice",
        "DELETE",
        &format!("/api/me/api-keys/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = call_with(&t.app, &key, "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED, "the key is dead");
}

/// **A view-only account writes nothing** — not even as the owner of an org.
#[tokio::test(flavor = "multi_thread")]
async fn a_view_only_account_writes_nothing() {
    let t = tenants("a_view_only_account_writes_nothing").await;

    // Alice is the owner of her org — and view-only all the same.
    let (status, _) = call_as(
        &t.app,
        "alice",
        "view-only",
        "POST",
        "/api/websites",
        Some(r#"{"name": "Another"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "no writing");

    // **Reading is its own.**
    let (status, list) = call_as(&t.app, "alice", "view-only", "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK, "reading is its own");
    assert_eq!(list.as_array().unwrap().len(), 1);
}

/// **The websites of an org are the org's** — and nobody else's.
#[tokio::test(flavor = "multi_thread")]
async fn each_account_sees_only_its_own_org() {
    let t = tenants("each_account_sees_only_its_own_org").await;

    // Alice sees her site, and not Bob's.
    let (status, list) = call(&t.app, "alice", "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|site| site["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![t.alice_site.as_str()], "only her own site");

    // Bob sees his.
    let (status, list) = call(&t.app, "bob", "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|site| site["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![t.bob_site.as_str()], "only his own site");
}

/// **A website that is not the caller's does not exist for them.**
#[tokio::test(flavor = "multi_thread")]
async fn another_orgs_website_is_not_there() {
    let t = tenants("another_orgs_website_is_not_there").await;

    // The website itself.
    let (status, _) = call(
        &t.app,
        "alice",
        "GET",
        &format!("/api/websites/{}", t.bob_site),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "it does not exist for her");

    // And its reports.
    let (status, _) = call(
        &t.app,
        "alice",
        "GET",
        &format!("/api/websites/{}/stats", t.bob_site),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "nor its numbers");

    // Her own is there.
    let (status, _) = call(
        &t.app,
        "alice",
        "GET",
        &format!("/api/websites/{}", t.alice_site),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
}

/// **The orgs of an account are its own** — the list is not the instance's.
#[tokio::test(flavor = "multi_thread")]
async fn the_orgs_of_an_account_are_its_own() {
    let t = tenants("the_orgs_of_an_account_are_its_own").await;

    let (status, teams) = call(&t.app, "alice", "GET", "/api/teams", None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = teams
        .as_array()
        .unwrap()
        .iter()
        .map(|team| team["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![t.alice_org.as_str()], "only her own org");
}

/// **A website is transferred into an org; it is never added to one.**
#[tokio::test(flavor = "multi_thread")]
async fn a_website_is_transferred_into_an_org() {
    let t = tenants("a_website_is_transferred_into_an_org").await;

    // Alice cannot put a website into Bob's org — she is not its owner.
    let (status, _) = call(
        &t.app,
        "alice",
        "POST",
        &format!("/api/websites/{}/transfer", t.alice_site),
        Some(&format!(r#"{{"orgId": "{}"}}"#, t.bob_org)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "not her org to put things in");

    // Bob moves his own site into his own org — it is already there.
    let (status, moved) = call(
        &t.app,
        "bob",
        "POST",
        &format!("/api/websites/{}/transfer", t.bob_site),
        Some(&format!(r#"{{"orgId": "{}"}}"#, t.bob_org)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the transfer works");
    assert_eq!(moved["orgId"], t.bob_org);

    // And Bob's site is still his.
    let (status, list) = call(&t.app, "bob", "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 1);
}

/// **The access code is the invitation** — the join by code.
#[tokio::test(flavor = "multi_thread")]
async fn the_access_code_opens_the_org() {
    let t = tenants("the_access_code_opens_the_org").await;

    // Bob reads Alice's org to get the code.
    let (status, org) = call(&t.app, "alice", "GET", &format!("/api/teams/{}", t.alice_org), None).await;
    assert_eq!(status, StatusCode::OK);
    let code = org["accessCode"].as_str().expect("the org has a code").to_string();

    // A code that opens nothing opens nothing.
    let (status, _) = call(
        &t.app,
        "bob",
        "POST",
        "/api/teams/join",
        Some(r#"{"accessCode": "no-such-code"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // The right one lets him in — as a member.
    let (status, joined) = call(
        &t.app,
        "bob",
        "POST",
        "/api/teams/join",
        Some(&format!(r#"{{"accessCode": "{code}"}}"#)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the code lets him in");
    assert_eq!(joined["id"], t.alice_org);

    // And now he sees her website — he is a member of her org.
    let (status, list) = call(&t.app, "bob", "GET", "/api/websites", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        list.as_array().unwrap().len(),
        2,
        "his own site and hers: {:?}",
        list
    );
}

/// **The roles have a rank** — a member may not touch somebody of their own
/// rank, and the owner is not given away.
#[tokio::test(flavor = "multi_thread")]
async fn the_roles_have_a_rank() {
    let t = tenants("the_roles_have_a_rank").await;

    // **Bob joins with the code** — only the owner and the manager may add a
    // member, so a member cannot add himself (Umami's rule).
    let (status, org) = call(
        &t.app,
        "alice",
        "GET",
        &format!("/api/teams/{}", t.alice_org),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let code = org["accessCode"].as_str().unwrap().to_string();
    let (status, _) = call(
        &t.app,
        "bob",
        "POST",
        "/api/teams/join",
        Some(&format!(r#"{{"accessCode": "{code}"}}"#)),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "the code lets him in");

    // And the owner may change a member of a lower rank (Bob is one).
    let (status, _) = call(
        &t.app,
        "alice",
        "POST",
        &format!("/api/teams/{}/members", t.alice_org),
        Some(r#"{"username": "bob", "role": "team-member"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // **A member may not change anybody.**
    let (status, _) = call(
        &t.app,
        "bob",
        "POST",
        &format!("/api/teams/{}/members", t.alice_org),
        Some(r#"{"username": "alice", "role": "team-view-only"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "a member manages nothing");

    // **And a member may not remove anybody.**
    let (status, _) = call(
        &t.app,
        "bob",
        "DELETE",
        &format!("/api/teams/{}/members/alice", t.alice_org),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "a member removes nobody");

    // **The owner is not given away** — the API grants the three below it.
    let (status, _) = call(
        &t.app,
        "alice",
        "POST",
        &format!("/api/teams/{}/members", t.alice_org),
        Some(r#"{"username": "bob", "role": "team-owner"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "the owner is not given away");

    // **A role that does not exist is refused.**
    let (status, _) = call(
        &t.app,
        "alice",
        "POST",
        &format!("/api/teams/{}/members", t.alice_org),
        Some(r#"{"username": "bob", "role": "wizard"}"#),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// **Only the owner may delete the org** — and the instance's admin above it.
#[tokio::test(flavor = "multi_thread")]
async fn only_the_owner_deletes_the_org() {
    let t = tenants("only_the_owner_deletes_the_org").await;

    // Bob is not the owner of Alice's org.
    let (status, _) = call(&t.app, "bob", "DELETE", &format!("/api/teams/{}", t.alice_org), None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Alice is.
    let (status, _) = call(&t.app, "alice", "DELETE", &format!("/api/teams/{}", t.alice_org), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}
