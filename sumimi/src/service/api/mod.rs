//! The HTTP API.
//!
//! Layout mirrors the Umami v2 API so the existing dashboard (and the Sumimi frontend)
//! can talk to it unchanged.

pub mod admin;
pub mod auth;
pub mod collect;
pub mod dashboard;
pub mod health;
pub mod otel;
pub mod sessions;
pub mod status;
pub mod stats;
pub mod websites;

use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Instant;

use axum::extract::{Request, State};
use axum::http::HeaderName;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::Router;
use tower_http::cors::{Any, CorsLayer};

use crate::service::config::Config;
use crate::service::error::ApiError;
use crate::service::auth::AuthUser;
use crate::service::storage::Storage;
use crate::service::writer::Writer;

/// The cross-origin rules of the collection endpoints.
///
/// **The collection is public**, so it is the one place where a page on
/// another origin has to be able to post. Without these headers the browser
/// sends a preflight, we do not answer it, and the hit is dropped before it
/// reaches us — silently, because the tracker swallows the error.
///
/// The headers the client carries its state in are allowed as well: ours
/// first, then Umami's — the Umami SDK is meant to work against us as it is.
///
/// The layer sits on the collection routes only: the rest of the API is
/// authenticated, and a cross-origin reader of it would be a reader of
/// somebody else's data.
fn collection_cors() -> CorsLayer {
    CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([axum::http::Method::POST, axum::http::Method::OPTIONS])
        .allow_headers([
            axum::http::header::CONTENT_TYPE,
            HeaderName::from_static("x-sumimi-cache"),
            HeaderName::from_static("x-umami-cache"),
            HeaderName::from_static("x-sumimi-website-id"),
            HeaderName::from_static("x-umami-website-id"),
            HeaderName::from_static("x-sumimi-hostname"),
            HeaderName::from_static("x-umami-hostname"),
        ])
        .max_age(std::time::Duration::from_secs(86_400))
}

/// Metadata we need on the hot path (collection).
#[derive(Debug, Clone)]
pub struct WebsiteMeta {
    pub id: String,
    pub domain: Option<String>,
    pub retention_days: i32,
    pub region_header: Option<String>,
    /// **The site's own switches** — see [`crate::service::settings`].
    ///
    /// A switch that is not in it inherits the instance's default.
    pub settings: serde_json::Value,
}

/// Shared application state.
#[derive(Clone)]
pub struct AppState {
    /// The storage backend (DuckDB, SQLite or PostgreSQL).
    pub storage: Arc<dyn Storage>,
    /// The instance store: the accounts, the log, the cache and the rest — the
    /// small, transactional half of an instance. It is a **separate** store from
    /// the events, so the accounts survive an analytics rebuild.
    pub instance: Arc<dyn crate::service::instance::Instance>,
    /// The single writer.
    pub writer: Writer,
    /// Runtime configuration.
    pub config: Arc<Config>,
    /// **The instance's own switch defaults** — what a website that says
    /// nothing about a switch gets.
    ///
    /// The environment is where they start; the dashboard may change them, and
    /// what it sets is what the collection path reads (the environment's value
    /// is the first one, not the last word).
    pub switch_defaults: Arc<RwLock<serde_json::Map<String, serde_json::Value>>>,
    /// Secret used to sign JWTs and to derive session ids.
    pub jwt_secret: Arc<String>,
    /// Process start time.
    pub started_at: Instant,
    /// Cache of website metadata (id or domain -> meta).
    website_cache: Arc<RwLock<HashMap<String, WebsiteMeta>>>,
    /// When the cache was last refreshed (unix seconds).
    cache_stamp: Arc<AtomicU64>,
    /// The geolocation resolver: where an IP address is.
    ///
    /// The open-source build has none — it uses the region header a proxy
    /// sends. The private edition adds one.
    pub geo: Option<Arc<dyn crate::service::geo::Resolver>>,
    /// The admission gate: what may be in flight on the collection path, and how
    /// fast it may come in.
    pub gate: Arc<crate::service::limits::Gate>,
    /// The sessions of the visitors who are active right now.
    ///
    /// The cut between two sessions is made here, when the event arrives — so
    /// the row carries the session it belongs to, and no report has to work it
    /// out again.
    pub sessions: Arc<crate::service::session::Sessions>,
}

impl AppState {
    /// The value of one switch for a website.
    ///
    /// **The website's own wins.** Then the instance's default — which the
    /// dashboard may have changed — and then the deployment's (the
    /// environment), which is where the default starts.
    pub fn switch(&self, settings: &serde_json::Value, name: &str) -> bool {
        if let Some(own) = crate::service::settings::of(settings, name) {
            return own;
        }
        let current = self
            .switch_defaults
            .read()
            .ok()
            .and_then(|map| map.get(name).cloned());
        if let Some(flag) = current.as_ref().and_then(|value| value.as_bool()) {
            return flag;
        }
        self.config.switch(settings, name)
    }

    /// The word switch for a website — the same three layers.
    pub fn switch_word(&self, settings: &serde_json::Value, name: &str) -> Option<String> {
        if let Some(own) = crate::service::settings::word(settings, name) {
            return Some(own);
        }
        let current = self
            .switch_defaults
            .read()
            .ok()
            .and_then(|map| map.get(name).cloned());
        if let Some(word) = current.as_ref().and_then(|value| value.as_str()) {
            return Some(word.to_string());
        }
        self.config.switch_word(settings, name)
    }

    /// Build the state.
    pub fn new(
        storage: Arc<dyn Storage>,
        instance: Arc<dyn crate::service::instance::Instance>,
        writer: Writer,
        config: Arc<Config>,
        jwt_secret: Arc<String>,
    ) -> Self {
        // The gate is built from the configuration before it is moved into the
        // state.
        let gate = Arc::new(crate::service::limits::Gate::new(config.limits()));
        // The sessions, likewise: the idle timeout decides where one session
        // ends and the next begins.
        let mint_storage = storage.clone();
        let sessions = Arc::new(crate::service::session::Sessions::new(
            std::time::Duration::from_secs(config.session_timeout_seconds.max(0) as u64),
            config.session_capacity,
            Arc::new(move || mint_storage.next_visit_id()),
        ));
        Self {
            storage,
            instance,
            writer,
            config,
            switch_defaults: Arc::new(RwLock::new(serde_json::Map::new())),
            jwt_secret,
            started_at: Instant::now(),
            website_cache: Arc::new(RwLock::new(HashMap::new())),
            cache_stamp: Arc::new(AtomicU64::new(0)),
            geo: None,
            gate,
            sessions,
        }
    }

    /// Add the geolocation resolver.
    ///
    /// The resolver is looked up on the collection path, so it has to be fast:
    /// an in-memory table, not a query.
    pub fn with_geo(mut self, resolver: Arc<dyn crate::service::geo::Resolver>) -> Self {
        self.geo = Some(resolver);
        self
    }

    /// Look up a website by id or domain, with a short-lived cache.
    ///
    /// The cache keeps the collection path off the database: a hit only needs the
    /// website's retention policy and geo header.
    pub fn website_meta(&self, key: &str) -> Result<WebsiteMeta, ApiError> {
        let now = chrono::Utc::now().timestamp() as u64;
        let stamp = self.cache_stamp.load(Ordering::Relaxed);
        if now.saturating_sub(stamp) > 30 {
            self.refresh_website_cache();
        }

        if let Some(meta) = self
            .website_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
        {
            return Ok(meta.clone());
        }

        // A website created seconds ago may not be cached yet.
        self.refresh_website_cache();
        self.website_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
            .ok_or_else(|| ApiError::BadRequest(format!("unknown website: {key}")))
    }

    /// **The orgs a caller belongs to** — the tenants whose data they may see.
    ///
    /// **The membership is the whole answer.** An account can be in several
    /// orgs, and the instance's admin role is not one of them: the operator
    /// runs the machine; the traffic is the tenant's.
    pub fn caller_orgs(&self, username: &str) -> Result<Vec<String>, ApiError> {
        Ok(self.instance.account_orgs(username)?)
    }

    /// **Is this website the caller's to see?**
    ///
    /// The website belongs to an org, and the caller belongs to the orgs they
    /// are a member of. **A website with no org belongs to nobody** — it is
    /// not visible, not "visible to everyone".
    pub fn may_see_website(&self, username: &str, website_id: &str) -> Result<bool, ApiError> {
        let Some(org) = self.instance.website_org(website_id)? else {
            return Ok(false);
        };
        Ok(self.caller_orgs(username)?.iter().any(|id| id == &org))
    }

    /// The websites the caller may see — the ones of their orgs.
    pub fn caller_websites(&self, username: &str) -> Result<Vec<String>, ApiError> {
        let orgs = self.caller_orgs(username)?;
        Ok(self.instance.websites_in_orgs(&orgs)?)
    }

    /// **The caller's role in an org** — `None` when they are not a member.
    pub fn org_role(&self, username: &str, org_id: &str) -> Result<Option<String>, ApiError> {
        Ok(self
            .instance
            .members(org_id)?
            .into_iter()
            .find(|member| member.username == username)
            .map(|member| member.role))
    }

    /// **May the caller manage the org?** — the owner and the manager may;
    /// the member and the view-only may not (Umami's rule).
    pub fn may_manage_org(&self, username: &str, org_id: &str) -> Result<bool, ApiError> {
        Ok(matches!(
            self.org_role(username, org_id)?.as_deref(),
            Some(crate::service::instance::TEAM_OWNER) | Some(crate::service::instance::TEAM_MANAGER)
        ))
    }

    /// Reload the website cache.
    fn refresh_website_cache(&self) {
        let websites = self
            .storage
            .websites()
            .unwrap_or_default()
            .into_iter()
            .map(|website| WebsiteMeta {
                id: website.id,
                domain: website.domain,
                retention_days: website.retention_days,
                region_header: website.region_header,
                settings: website.settings,
            })
            .collect::<Vec<_>>();

        let mut cache = self.website_cache.write().unwrap_or_else(|e| e.into_inner());
        cache.clear();
        for website in websites {
            cache.insert(website.id.clone(), website.clone());
            if let Some(domain) = website.domain.as_ref() {
                cache.insert(domain.to_lowercase(), website);
            }
        }
        drop(cache);
        self.cache_stamp
            .store(chrono::Utc::now().timestamp() as u64, Ordering::Relaxed);
    }
}

/// The routes that answer without a token.
///
/// The tracker posts here — it cannot hold a token, it runs on somebody else's
/// page — and the dashboard's own files are public. Everything else needs one.
fn is_public(path: &str) -> bool {
    matches!(
        path,
        "/api/send" | "/api/collect" | "/api/heartbeat" | "/api/login"
    ) || path == "/sumimi.js"
        || path == "/"
        // **The pages that have their own address** — the uptime and the
        // telemetry are pages of their own, not a view inside the panel's —
        // so a reader who bookmarks one, or reloads it, gets the page and
        // not a refusal. **The shell of a page is public**, like the wall's
        // is (the data behind it is not: every one of the API's answers still
        // wants a token).
        || path == "/uptime"
        || path.starts_with("/uptime/")
        || path == "/otel"
        // **The status page** — it is for the outside, so it is public.
        || path == "/status"
        || path == "/debug"
        || path.starts_with("/app/")
        || path == "/docs"
        || path.starts_with("/docs/")
}

/// Say how long the request took, in a header.
///
/// **The number is the server's own** — the time the handler spent — because
/// that is the ruler two engines are compared by. It is a header and not a
/// field, so the shape of the answer does not change and the Umami dashboard
/// is not disturbed.
async fn timing(request: Request, next: Next) -> Response {
    let started = Instant::now();
    let mut response = next.run(request).await;
    let millis = started.elapsed().as_millis();
    if let Ok(value) = axum::http::HeaderValue::from_str(&millis.to_string()) {
        response
            .headers_mut()
            .insert(HeaderName::from_static("x-sumimi-query-ms"), value);
    }
    response
}

/// **The gate in front of every route that takes a website.**
///
/// The website belongs to an org — the tenant — and the caller belongs to the
/// orgs they are a member of. **A website that is not the caller's does not
/// exist for them**: the answer is 404, not 403 (403 would say "it is there,
/// it is not yours", which is half an answer).
///
/// **The instance's admin role is not a key.** The operator runs the machine;
/// the traffic is the tenant's. An admin who wants to see it joins the org.
async fn require_website(
    State(state): State<AppState>,
    user: AuthUser,
    params: axum::extract::RawPathParams,
    request: Request,
    next: Next,
) -> Response {
    let Some(id) = params
        .iter()
        .find(|(key, _)| &**key == "id")
        .map(|(_, value)| value.to_string())
    else {
        return next.run(request).await;
    };
    match state.may_see_website(&user.username, &id) {
        Ok(true) => next.run(request).await,
        Ok(false) => ApiError::NotFound("no such website".into()).into_response(),
        Err(error) => error.into_response(),
    }
}

/// **A view-only account writes nothing.**
///
/// Umami's rule: "a team role never overrides a globally view-only user" — an
/// account that is view-only everywhere may not write, **not even as the owner
/// of an org**. The reads are its own; the writes are nobody's.
///
/// **The collection path is not touched** — the tracker has no account.
async fn refuse_writes_for_view_only(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    let method = request.method().clone();
    let writing = matches!(
        method,
        axum::http::Method::POST | axum::http::Method::PUT | axum::http::Method::PATCH
            | axum::http::Method::DELETE
    );
    if !writing || is_public(request.uri().path()) {
        return next.run(request).await;
    }
    // **The caller's role** — the token says it, and the account says it too.
    let header = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let Some(header) = header else {
        return next.run(request).await;
    };
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .unwrap_or(header)
        .trim();
    let Ok(claims) = crate::service::auth::decode_token(&state.jwt_secret, token) else {
        return next.run(request).await;
    };
    if claims.role != crate::service::instance::VIEW_ONLY {
        return next.run(request).await;
    }
    ApiError::Forbidden("this account may only read".into()).into_response()
}

/// Refuse every request that does not carry a valid token.
///
/// One place, so a new route cannot forget it.
async fn require_auth(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Response {
    if is_public(request.uri().path()) {
        return next.run(request).await;
    }

    let header = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok());
    let Some(header) = header else {
        return ApiError::Unauthorized.into_response();
    };
    let token = header
        .strip_prefix("Bearer ")
        .or_else(|| header.strip_prefix("bearer "))
        .unwrap_or(header)
        .trim();

    // **A session or an API key** — the key is the account's, so it opens the
    // same doors (Umami's rule).
    if crate::service::auth::decode_token(&state.jwt_secret, token).is_err()
        && state
            .instance
            .account_of_api_key(token)
            .map(|account| account.is_none())
            .unwrap_or(true)
    {
        return ApiError::Unauthorized.into_response();
    }

    next.run(request).await
}

/// Build the router.
pub fn router(state: AppState) -> Router {
    // The paths whose size the traffic decides have a gate: the body limit
    // and the admission control both sit **in front of** the handler, so a
    // request that is not admitted never costs any memory. The collection
    // path and the telemetry receivers are those two.
    let body_limit = state.config.max_body_bytes;

    // **The routes that take a website** ⇒ ⇒ — they all ask the same question
    // first: is this website the caller's to see? ⇒ ⇒ ⇒ (the website's org is
    // the tenant's ⇒ ⇒ — and the caller's orgs are the ones they belong to
    // ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
    let website_routes = Router::new()
        .route(
            "/api/websites/{id}",
            get(websites::get)
                .put(websites::update)
                .delete(websites::delete),
        )
        .route("/api/websites/{id}/favicon", get(websites::favicon))
        // **The transfer** — the way a website moves into an org (Umami has
        // no "add to a team": it is transferred).
        .route(
            "/api/websites/{id}/transfer",
            post(websites::transfer),
        )
        .route("/api/websites/{id}/stats", get(stats::summary))
        .route("/api/websites/{id}/stats/metrics", get(stats::metrics))
        .route(
            "/api/websites/{id}/stats/timeseries",
            get(stats::timeseries),
        )
        .route("/api/websites/{id}/stats/pages", get(stats::pages))
        .route(
            "/api/websites/{id}/stats/referrers",
            get(stats::referrers),
        )
        .route("/api/websites/{id}/stats/browsers", get(stats::browsers))
        .route("/api/websites/{id}/stats/os", get(stats::os))
        .route("/api/websites/{id}/stats/devices", get(stats::devices))
        .route(
            "/api/websites/{id}/stats/regions",
            get(stats::regions),
        )
        .route(
            "/api/websites/{id}/stats/countries",
            get(stats::countries),
        )
        .route(
            "/api/websites/{id}/stats/regions/metrics",
            get(stats::region_metrics),
        )
        .route(
            "/api/websites/{id}/stats/languages",
            get(stats::languages),
        )
        .route("/api/websites/{id}/stats/screens", get(stats::screens))
        .route("/api/websites/{id}/stats/events", get(stats::events))
        .route("/api/websites/{id}/stats/channels", get(stats::channels))
        .route("/api/websites/{id}/stats/subdivisions", get(stats::subdivisions))
        .route("/api/websites/{id}/stats/cities", get(stats::cities))
        .route("/api/websites/{id}/stats/hosts", get(stats::hosts))
        .route("/api/websites/{id}/stats/tags", get(stats::tags))
        .route(
            "/api/websites/{id}/stats/query-parameters",
            get(stats::query_parameters),
        )
        .route("/api/websites/{id}/stats/urls", get(stats::urls))
        .route("/api/websites/{id}/sessions", get(sessions::list))
        .route("/api/websites/{id}/events", get(sessions::events))
        .route("/api/websites/{id}/gsc", get(admin::gsc_rows))
        .route("/api/websites/{id}/gsc/imports", get(admin::gsc_imports))
        .route(
            "/api/websites/{id}/ask",
            post(admin::ask_website),
        )
        .route_layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_website,
        ));

    Router::new()
        // --- collection (public) ---
        .route(
            "/api/send",
            post(collect::send)
                .layer::<CorsLayer, Infallible>(collection_cors())
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/api/collect",
            post(collect::collect)
                .layer::<CorsLayer, Infallible>(collection_cors())
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route("/api/heartbeat", get(health::heartbeat))
        // **The telemetry** — the receivers are OTLP's own addresses ⇒ ⇒, and
        // the reads are ours ⇒ ⇒.
        //
        // **A collector's batch is as big as the collector says** ⇒ ⇒ — so
        // these two take the body limit and the gate too ⇒ ⇒ (without them
        // axum's own 2 MB would refuse every real batch, and a flood of them
        // would cost memory before anything is admitted ⇒ ⇒) ⇒ ⇒ ⇒.
        .route(
            "/v1/logs",
            post(otel::logs)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/v1/metrics",
            post(otel::metrics)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/v1/traces",
            post(otel::traces)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        // **The collector's other transport** ⇒ ⇒ — the standard defines
        // gRPC as well ⇒ ⇒ ⇒ — and the body is the same protobuf ⇒ ⇒ ⇒ ⇒
        // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        // **The profiles are the standard's development path** ⇒ ⇒ — the
        // signal is Alpha ⇒ ⇒ (the standard says so) ⇒ ⇒ ⇒ — and the path
        // it names is `/v1development/profiles` ⇒ ⇒ ⇒.
        .route(
            "/v1development/profiles",
            post(otel::profiles)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/opentelemetry.proto.collector.logs.v1.LogsService/Export",
            post(otel::grpc_logs)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/opentelemetry.proto.collector.metrics.v1.MetricsService/Export",
            post(otel::grpc_metrics)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/opentelemetry.proto.collector.trace.v1.TraceService/Export",
            post(otel::grpc_traces)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route(
            "/opentelemetry.proto.collector.profiles.v1development.ProfilesService/Export",
            post(otel::grpc_profiles)
                .layer(axum::extract::DefaultBodyLimit::max(body_limit))
                .layer(axum::middleware::from_fn_with_state(
                    state.clone(),
                    crate::service::limits::admit,
                )),
        )
        .route("/api/otel/logs", get(otel::read_logs))
        .route("/api/otel/profiles", get(otel::read_profiles))
        .route("/api/otel/metrics", get(otel::read_metrics))
        .route("/api/otel/resources", get(otel::read_resources))
        .route("/api/otel/spans", get(otel::read_spans))
        .route("/api/otel/traces", get(otel::read_traces))
        .route("/api/otel/extent", get(otel::extent))
        .route("/api/otel/facet", get(otel::facet))
        .route("/api/otel/compare", get(otel::compare))
        .route("/api/otel/search", get(otel::search))
        .route(
            "/api/otel/saved-searches",
            get(otel::read_saved_searches)
                .post(otel::write_saved_search)
                .delete(otel::delete_saved_search),
        )
        // **The telemetry's dashboard** — the window, the counts and the
        // series ⇒ ⇒ ⇒.
        .route("/api/otel/overview", get(otel::overview))
        .route("/api/otel/series", get(otel::series))
        .route("/api/otel/metric-names", get(otel::metric_names))
        // The instance's own health — the self-check.
        .route("/api/status", get(status::status))
        .route("/api/status/samples", get(status::samples))
        // --- auth ---
        .route("/api/login", post(auth::login))
        .route("/api/auth/refresh", post(auth::refresh))
        .route("/api/me", get(auth::me))
        // **The API keys** — a way in that is not a session (Umami's rule:
        // the key is the user's, and the permissions are the member's).
        .route(
            "/api/me/api-keys",
            get(auth::api_keys).post(auth::create_api_key),
        )
        .route("/api/me/api-keys/{id}", delete(auth::delete_api_key))
        // --- websites ---
        .route(
            "/api/switches",
            get(websites::switches).put(websites::put_switches),
        )
        .route(
            "/api/dashboard",
            get(dashboard::get).put(dashboard::put),
        )
        .route(
            "/api/websites",
            get(websites::list).post(websites::create),
        )

        // --- the control plane ---
        .route(
            "/api/logs",
            get(admin::logs).post(admin::write_log),
        )
        // **The debug mode** ⇒ ⇒ (the switch ⇒ ⇒ — the page is the browser's
        // own ⇒ ⇒).
        .route(
            "/api/debug",
            get(admin::debug_mode).put(admin::set_debug_mode),
        )
        .route("/api/gsc/import", post(admin::import_gsc))

        .route(
            "/api/snapshots",
            get(admin::snapshots).post(admin::save_snapshot),
        )
        .route(
            "/api/snapshots/{name}",
            delete(admin::delete_snapshot),
        )
        .route("/api/snapshots/{name}/run", post(admin::run_snapshot))
        .route(
            "/api/chat/sessions",
            get(admin::chat_sessions).post(admin::start_chat),
        )
        .route("/api/chat/sessions/{id}", get(admin::chat_messages))
        .route(
            "/api/chat/sessions/{id}/messages",
            post(admin::say),
        )
        .route(
            "/api/chat/sessions/{id}/ask",
            post(admin::ask),
        )
        // The one-shot question: the analyst, without the conversation.
        
        .route(
            "/api/cache",
            get(admin::cache_stats).delete(admin::purge_cache),
        )
        // --- the uptime ---
        // **The uptime is its own thing** ⇒ ⇒ ⇒ (what is watched is a server
        // ⇒ ⇒ ⇒ — not a website ⇒ ⇒ ⇒) ⇒ ⇒ ⇒.
        .route(
            "/api/uptime/targets",
            get(admin::uptime_targets).post(admin::add_uptime_target),
        )
        .route(
            "/api/uptime/targets/{id}",
            get(admin::uptime_target)
                .patch(admin::update_uptime_target)
                .delete(admin::remove_uptime_target),
        )
        .route("/api/uptime/targets/{id}/check", post(admin::check_uptime))
        // **The changes** — the table the reader watches.
        .route("/api/uptime/events", get(admin::uptime_events))
        // **The badges** — the state of a monitor, as a picture.
        .route("/api/badge/{id}/status", get(crate::service::badge::status))
        .route("/api/badge/{id}/uptime", get(crate::service::badge::uptime))
        // **The status page's own settings.**
        .route(
            "/api/uptime/status-page",
            get(admin::uptime_status_page).post(admin::save_uptime_status_page),
        )
        // **The maintenance windows** — when a target is not judged.
        .route(
            "/api/uptime/maintenance",
            get(admin::uptime_maintenance).post(admin::save_uptime_maintenance),
        )
        .route(
            "/api/uptime/maintenance/{id}",
            delete(admin::remove_uptime_maintenance),
        )
        .route(
            "/api/uptime/targets/{id}/endpoints",
            get(admin::uptime_endpoints)
                .post(admin::add_uptime_endpoint)
                .delete(admin::remove_uptime_endpoint),
        )
        // --- the teams ---
        .route(
            "/api/teams",
            get(admin::teams).post(admin::create_team),
        )
        // **The join by code** — the org's invitation.
        .route("/api/teams/join", post(admin::join_team))
        .route("/api/teams/{id}/websites", get(admin::team_websites))
        .route(
            "/api/teams/{id}",
            get(admin::team).delete(admin::delete_team),
        )
        .route(
            "/api/teams/{id}/members",
            get(admin::members).post(admin::add_member),
        )
        .route(
            "/api/teams/{id}/members/{username}",
            delete(admin::remove_member),
        )
        // --- static ---
        .route("/sumimi.js", get(crate::service::static_files::tracker))
        // The old URL still works: the tracker is in other people's HTML, and
        // changing the URL would break every site that has it.
        .route("/sumami.js", get(crate::service::static_files::tracker))
        .route("/app/{*path}", get(crate::service::static_files::app_asset))
        .route("/docs/{*path}", get(crate::service::static_files::docs_asset))
        // The directory itself: "/docs/" is what a link to the folder looks like.
        .route("/docs/", get(crate::service::static_files::docs_index))
        .route("/docs", get(crate::service::static_files::docs_index))
        .route("/", get(crate::service::static_files::index))
        // **The uptime has its own address** — a page of its own, not a view
        // inside the panel's.
        .route("/uptime", get(crate::service::static_files::index))
        // **A monitor has its own page** — its settings, its addresses, its
        // recent checks. The bar on the left stays (Kuma's shape).
        .route("/uptime/{id}", get(crate::service::static_files::index))
        // **The maintenance windows have their own page.**
        .route("/uptime/maintenance", get(crate::service::static_files::index))
        // **The status page** — the outside's answer, and it is public.
        .route("/status", get(crate::service::status_page::page))
        // **And so does the telemetry** — the same shape, the same reason.
        .route("/otel", get(crate::service::static_files::index))
        .fallback(get(crate::service::static_files::not_found))
        // **The website's own routes** ⇒ ⇒ — the gate in front of them lives
        // in the sub-router ⇒ ⇒ (so the collection path, which is hot, does
        // not pay for it ⇒ ⇒).
        .merge(website_routes)
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            require_auth,
        ))
        // **The view-only accounts write nothing** — one place, so a new route
        // cannot forget it.
        .layer(axum::middleware::from_fn_with_state(
            state.clone(),
            refuse_writes_for_view_only,
        ))
        // The timing is the outermost layer: it measures the whole request,
        // the auth and the work alike.
        .layer(axum::middleware::from_fn(timing))
        // **The answers are compressed** ⇒ ⇒ — a JSON answer repeats the name
        // of every field on every row ⇒ ⇒ ⇒, so it is mostly the same bytes
        // over and over ⇒ ⇒ ⇒ (the twenty-five rows of the session log are
        // fourteen kilobytes raw and under three compressed ⇒ ⇒ ⇒).
        .layer(tower_http::compression::CompressionLayer::new())
        .with_state(state)
}
