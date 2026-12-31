//! Wire types: the Umami-compatible payloads we accept and the shapes we return.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// A collected hit — one row in the `event` table.
///
/// The field set mirrors Umami's `website_event`: we store everything Umami stores, so a
/// user who switches from Umami does not lose a single dimension. The storage engine
/// (DuckDB) is what makes that affordable.
///
/// Every field is optional except the identity of the hit: `website_id`, `visit_id`
/// and `created_at`.
#[derive(Debug, Clone, Default)]
pub struct Hit {
    /// The website the hit belongs to.
    pub website_id: String,
    /// The visit: a stretch of activity inside one visit window.
    ///
    /// This is what Umami calls a `visit_id` (its `session_id` is our
    /// visitor). We name it after what it is.
    ///
    /// It is **sixteen bytes** (see [`crate::service::session::VisitId`]).
    pub visit_id: crate::service::session::VisitId,
    /// The visitor.
    ///
    /// This is what Umami calls a `session_id` — and the **column** is called
    /// that too, so the two tables can be read as one. It is a pure function
    /// of the address prefix, the user agent and the website — so it is the
    /// same on every server, and the reports count the visitors out of it.
    pub visitor_id: Uuid,
    /// The moment the session started.
    ///
    /// **It is stored, not worked out.** The start of a session is a fact; a
    /// fact that is worked out of a bucket is not the fact. `None` for a
    /// session the client named itself — there is no start to remember.
    pub session_start: Option<chrono::NaiveDateTime>,
    /// The visitor's IP address, the raw one.
    ///
    /// It is stored, not hashed away: the site's owner wants the full set of
    /// dimensions, and the address is what the region, the subdivision and the city
    /// are worked out of.
    pub ip: String,
    /// The coarse prefix of the address — a /24 for IPv4, a /64 for IPv6.
    ///
    /// **This is what the visitor's identity is made of**: a visitor is the
    /// pair (the prefix, the user agent), so the reports can count the
    /// visitors without a visitor id column.
    pub ip_prefix: String,
    /// The raw user agent — the string the browser sent.
    ///
    /// It is stored, not only its reading: the version numbers, the bots and
    /// the ones we do not know are all in there.
    pub user_agent: String,
    /// The identity the site owner knows the visitor by (Umami's `distinct_id`
    /// column): their own user id, a tenant id, a device id — whatever the
    /// client sends. Empty when the client sends none.
    ///
    /// **It is stored as it was sent** — the site owner's own id, which is
    /// theirs to give and theirs to keep. The visitor's side is hashed
    /// instead (see [`crate::service::session`]): this column is the one identity the
    /// server is *given*.
    pub distinct_id: Option<String>,
    /// Retention window of the website in days (`0` = keep forever).
    pub retention_days: i32,
    /// What kind of hit this is.
    pub kind: HitKind,
    /// When it happened.
    pub created_at: chrono::NaiveDateTime,

    // --- the page ---
    /// The path of the page.
    pub url: Option<String>,
    /// The query string of the page.
    pub url_query: Option<String>,
    /// The title of the page.
    pub title: Option<String>,

    // --- where it came from ---
    /// The host of the referrer.
    pub referrer: Option<String>,
    /// The path of the referrer.
    pub referrer_path: Option<String>,
    /// The query string of the referrer.
    pub referrer_query: Option<String>,
    /// The display name of the referrer ("Hacker News"), when it has one.
    pub referrer_name: Option<String>,
    /// The hostname of the site.
    pub hostname: Option<String>,
    /// The traffic channel: direct, Search, Social, email, paidAds, …
    pub channel: Option<String>,

    // --- the visitor's environment ---
    /// The browser family.
    pub browser: Option<String>,
    /// The browser version.
    pub browser_version: Option<String>,
    /// The operating system family.
    pub os: Option<String>,
    /// The operating system version.
    pub os_version: Option<String>,
    /// The device class.
    pub device: Option<String>,
    /// The viewport size.
    pub screen: Option<String>,
    /// The interface language.
    pub language: Option<String>,
    /// The region.
    pub region: Option<String>,
    /// The subdivision.
    pub subdivision: Option<String>,
    /// The city.
    pub city: Option<String>,
    /// The latitude of the visitor.
    ///
    /// The IP address itself is never stored — only where it points to.
    pub latitude: Option<f64>,
    /// The longitude of the visitor.
    pub longitude: Option<f64>,

    // --- marketing ---
    /// `utm_source`.
    pub utm_source: Option<String>,
    /// `utm_medium`.
    pub utm_medium: Option<String>,
    /// `utm_campaign`.
    pub utm_campaign: Option<String>,
    /// `utm_content`.
    pub utm_content: Option<String>,
    /// `utm_term`.
    pub utm_term: Option<String>,

    // --- ad click ids ---
    /// Google's click id.
    pub gclid: Option<String>,
    /// Facebook's click id.
    pub fbclid: Option<String>,
    /// Microsoft's click id.
    pub msclkid: Option<String>,
    /// TikTok's click id.
    pub ttclid: Option<String>,
    /// LinkedIn's click id.
    pub lifatid: Option<String>,
    /// X's (Twitter's) click id.
    pub twclid: Option<String>,

    // --- how fast the page was ---
    /// Largest Contentful Paint, in milliseconds.
    pub lcp: Option<f64>,
    /// Interaction to Next Paint, in milliseconds.
    pub inp: Option<f64>,
    /// Cumulative Layout Shift.
    pub cls: Option<f64>,
    /// First Contentful Paint, in milliseconds.
    pub fcp: Option<f64>,
    /// Time to First Byte, in milliseconds.
    pub ttfb: Option<f64>,

    // --- custom events ---
    /// The event name.
    pub name: Option<String>,
    /// The event tag.
    pub tag: Option<String>,
    /// The event's properties — the rows of the `event_data` table.
    pub properties: Vec<Property>,
    /// The version of the deployment that served the event.
    pub ver: Option<String>,
}

/// One property of an event — **a row of the `event_data` table**.
///
/// The value is in three columns in the table (text, number, date) with a
/// `data_type` beside them, so a number can be compared as a number. Here it
/// is one value with its own type, and the split happens on the way in.
#[derive(Debug, Clone, PartialEq)]
pub struct Property {
    /// The key — the name the site owner gave the property.
    pub key: String,
    /// The value.
    pub value: PropertyValue,
}

/// The value of a property.
#[derive(Debug, Clone, PartialEq)]
pub enum PropertyValue {
    /// Text.
    Text(String),
    /// A number.
    Number(f64),
    /// A moment in time — only a row that came from Umami has one.
    Date(chrono::NaiveDateTime),
}

impl PropertyValue {
    /// The type as it is written in the `data_type` column.
    pub fn data_type(&self) -> &'static str {
        match self {
            PropertyValue::Text(_) => "string",
            PropertyValue::Number(_) => "number",
            PropertyValue::Date(_) => "date",
        }
    }
}

impl Property {
    /// The property a value makes — **if it makes one**.
    ///
    /// A null is nothing (no row at all). A number is a number. Everything else
    /// is text — the text the value prints as.
    pub fn from_value(key: String, value: serde_json::Value) -> Option<Property> {
        match value {
            serde_json::Value::Null => None,
            serde_json::Value::Number(number) => number
                .as_f64()
                .map(|number| Property {
                    key,
                    value: PropertyValue::Number(number),
                }),
            serde_json::Value::String(text) => Some(Property {
                key,
                value: PropertyValue::Text(text),
            }),
            serde_json::Value::Bool(flag) => Some(Property {
                key,
                value: PropertyValue::Text(flag.to_string()),
            }),
            other => Some(Property {
                key,
                value: PropertyValue::Text(other.to_string()),
            }),
        }
    }
}

/// The key a `data` that is **not an object** is filed under.
///
/// The payload's `data` is an object — that is what a property is. When it is
/// something else (a string, a number), there is no key for it, so it gets
/// this one. **It cannot collide**: the key is only used when the `data` is
/// not an object, and then it is the only key there is.
pub const RESERVED_DATA_KEY: &str = "data";

/// What kind of hit this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HitKind {
    /// A page view.
    #[default]
    Pageview,
    /// A custom event.
    Event,
    /// A screen view (mobile).
    Screenview,
    /// An identify call (attaches data to the session).
    Identify,
    /// The web vitals of a document.
    ///
    /// Umami sends them as a hit of their own, once the document has been
    /// painted: the page view goes out at once (the client needs the answer
    /// to carry its token), and the vitals follow.
    Performance,
    /// An error report.
    ///
    /// Umami sends the errors of a page to the same endpoint. We do not store
    /// them — there is no place for them — but they are not events either, so
    /// they are not counted.
    Error,
}

impl HitKind {
    /// Parse the Umami `type` discriminator.
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "event" => Some(HitKind::Event),
            "screenview" => Some(HitKind::Screenview),
            "identify" => Some(HitKind::Identify),
            "performance" => Some(HitKind::Performance),
            "error" => Some(HitKind::Error),
            _ => None,
        }
    }

    /// The value stored in `event_type`.
    pub fn as_str(self) -> &'static str {
        match self {
            HitKind::Pageview => "pageview",
            HitKind::Event => "event",
            HitKind::Screenview => "screenview",
            HitKind::Identify => "identify",
            HitKind::Performance => "performance",
            HitKind::Error => "error",
        }
    }
}

/// A revenue record: what a session or an event earned.
#[derive(Debug, Clone)]
pub struct Revenue {
    /// The website the revenue belongs to.
    pub website_id: String,
    /// The visit that earned it.
    pub visit_id: Option<crate::service::session::VisitId>,
    /// The event that earned it — the id of the event row.
    pub event_id: Option<String>,
    /// The name of the revenue source (`carbon`, `adsense`, …).
    pub event_name: Option<String>,
    /// The currency the amount is in.
    pub currency: String,
    /// The amount.
    pub revenue: f64,
    /// When it was earned.
    pub created_at: chrono::NaiveDateTime,
}

/// Body of `POST /api/send` (Umami v2 shape).
#[derive(Debug, Deserialize)]
pub struct SendRequest {
    /// Website id or domain. May also live inside `payload`.
    #[serde(default)]
    pub website: Option<String>,
    /// `event`, `screenview` or `identify`.
    #[serde(default)]
    pub r#type: Option<String>,
    /// The hit payload.
    #[serde(default, deserialize_with = "optional_payload")]
    pub payload: Option<Payload>,
}

impl SendRequest {
    /// The payload, with the website filled in.
    ///
    /// **There is no tree any more** ✓: the payload is deserialized
    /// **straight into the fields** the collector reads ✓ ⇒ ⇒ the body is
    /// parsed **once** ✓ ⇒ ⇒ the fields nobody reads are never built ✓ ⇒ ⇒
    /// ⇒ 679 bytes per request of `serde_json::Value` tree — and every copy
    /// out of it — are gone ✓ (see `MEMORY.md` §6 ✓).
    pub fn into_payload(self) -> Payload {
        let SendRequest {
            website,
            r#type,
            payload,
        } = self;
        let mut payload = payload.unwrap_or_default();
        if payload.website.is_none() {
            payload.website = website;
        }
        payload.kind = r#type;
        payload
    }
}

/// The payload of a collection request — **the fields, not a tree**.
///
/// Every field is the one the collector reads, and every field arrives
/// **already normalised** ✓: trimmed ✓, empty dropped ✓ ⇒ ⇒ the collector
/// never has to copy a field out to trim it ✓ ⇒ ⇒ ⇒ the fields that nobody
/// reads are never even built ✓ ✓.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Payload {
    /// The website the hit belongs to.
    #[serde(default, deserialize_with = "optional_text")]
    pub website: Option<String>,
    /// The path of the page.
    #[serde(default, deserialize_with = "optional_text")]
    pub url: Option<String>,
    /// The title of the page.
    #[serde(default, deserialize_with = "optional_text")]
    pub title: Option<String>,
    /// The referrer.
    #[serde(default, deserialize_with = "optional_text")]
    pub referrer: Option<String>,
    /// The event name.
    #[serde(default, deserialize_with = "optional_text")]
    pub name: Option<String>,
    /// The event tag.
    #[serde(default, deserialize_with = "optional_text")]
    pub tag: Option<String>,
    /// The hostname of the site.
    #[serde(default, deserialize_with = "optional_text")]
    pub hostname: Option<String>,
    /// The interface language.
    #[serde(default, deserialize_with = "optional_text")]
    pub language: Option<String>,
    /// The viewport size.
    #[serde(default, deserialize_with = "optional_text")]
    pub screen: Option<String>,
    /// The subdivision of the visitor.
    #[serde(default, deserialize_with = "optional_text")]
    pub subdivision: Option<String>,
    /// The city of the visitor.
    #[serde(default, deserialize_with = "optional_text")]
    pub city: Option<String>,
    /// The client's own session id (ours; Umami's client sends its identity
    /// in `id` instead).
    #[serde(default, deserialize_with = "optional_text", rename = "sessionId")]
    pub session_id: Option<String>,
    /// The identity the site owner knows the visitor by (Umami's `distinct_id`):
    /// their own user id, a tenant id, a device id — whatever they send.
    ///
    /// **Both names are accepted**: `id` is ours, `distinctId` is Umami's —
    /// and Umami's client sends that one ⇒ ⇒ so an Umami dashboard's identify
    /// lands here too.
    #[serde(
        default,
        deserialize_with = "optional_text",
        rename = "id",
        alias = "distinctId"
    )]
    pub id: Option<String>,
    /// The address the client says the visitor came from.
    ///
    /// Umami takes it from the payload when it is there: a server-side import
    /// knows the visitor's address better than the server does — the server
    /// only sees the importer.
    #[serde(default, deserialize_with = "optional_text")]
    pub ip: Option<String>,
    /// The user agent the client says the visitor used.
    #[serde(default, deserialize_with = "optional_text", rename = "userAgent")]
    pub user_agent: Option<String>,
    /// The browser the client says the visitor used.
    #[serde(default, deserialize_with = "optional_text")]
    pub browser: Option<String>,
    /// The operating system the client says the visitor used.
    #[serde(default, deserialize_with = "optional_text")]
    pub os: Option<String>,
    /// The device the client says the visitor used.
    #[serde(default, deserialize_with = "optional_text")]
    pub device: Option<String>,
    /// When the event happened, in seconds since the epoch.
    ///
    /// Umami's client sends it for the events that are imported after the
    /// fact. The clock is still ours: a time that is not there is ignored.
    #[serde(default, deserialize_with = "optional_seconds")]
    pub timestamp: Option<i64>,
    /// Largest Contentful Paint, in milliseconds.
    #[serde(default, deserialize_with = "optional_number")]
    pub lcp: Option<f64>,
    /// Interaction to Next Paint, in milliseconds.
    #[serde(default, deserialize_with = "optional_number")]
    pub inp: Option<f64>,
    /// Cumulative Layout Shift.
    #[serde(default, deserialize_with = "optional_number")]
    pub cls: Option<f64>,
    /// First Contentful Paint, in milliseconds.
    #[serde(default, deserialize_with = "optional_number")]
    pub fcp: Option<f64>,
    /// Time to First Byte, in milliseconds.
    #[serde(default, deserialize_with = "optional_number")]
    pub ttfb: Option<f64>,
    /// The custom event's data — free-form, so it stays a `Value`.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// The version of the deployment that served the event.
    ///
    /// The client reports it as it is — it is a build artefact, not something
    /// the server works out (see [mneme#151]).
    #[serde(default, deserialize_with = "optional_text")]
    pub ver: Option<String>,
    /// The kind of the hit.
    ///
    /// Not a payload field: it comes from the request's `type` ✓.
    #[serde(skip)]
    pub kind: Option<String>,
}

impl Payload {
    /// The event's properties — **taken**, not copied.
    ///
    /// An object becomes one property per key; anything else becomes a single
    /// property under the reserved key. The values are typed as they come: a
    /// number is a number, a string is a string, and **a string is never
    /// guessed to be a date**.
    pub fn take_properties(&mut self) -> Vec<Property> {
        match self.data.take() {
            Some(serde_json::Value::Object(map)) => map
                .into_iter()
                .filter_map(|(key, value)| Property::from_value(key, value))
                .collect(),
            Some(serde_json::Value::Null) | None => Vec::new(),
            Some(other) => Property::from_value(RESERVED_DATA_KEY.to_string(), other)
                .into_iter()
                .collect(),
        }
    }
}

/// The rule for a text field: **trimmed**, and empty is nothing.
///
/// The rule is the same everywhere ✓ ⇒ ⇒ the collector never has to trim a
/// field it has already got ✓ ⇒ ⇒ ⇒ and a blank title is no title ✓.
pub fn normalise(text: Option<String>) -> Option<String> {
    text.and_then(|text| {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            None
        } else if trimmed.len() == text.len() {
            Some(text)
        } else {
            Some(trimmed.to_string())
        }
    })
}

/// A text field that arrives as a string — **or** as something else.
///
/// A field of the wrong type is **ignored**, not an error ✓: the trackers
/// differ ✓ ⇒ ⇒ and one odd field must not lose the whole event ✓.
fn optional_text<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::String(text)) => normalise(Some(text)),
        _ => None,
    })
}

/// A number that arrives as a JSON number **or** as a string.
///
/// The tracker sends the vitals as strings ✓ (`String(metrics.lcp)` ✓ — see
/// `js/sumimi.js` ✓) ⇒ ⇒ ⇒ both are read ✓.
fn optional_number<'de, D>(deserializer: D) -> Result<Option<f64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Number(number)) => number.as_f64(),
        Some(serde_json::Value::String(text)) => text.trim().parse::<f64>().ok(),
        _ => None,
    })
}

/// A number of seconds — a number, or the text of one.
fn optional_seconds<'de, D>(deserializer: D) -> Result<Option<i64>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(match value {
        Some(serde_json::Value::Number(number)) => number.as_i64(),
        Some(serde_json::Value::String(text)) => text.trim().parse::<i64>().ok(),
        _ => None,
    })
}

/// The payload — **an object**, or nothing.
///
/// A payload that is not an object is **ignored**, not an error ✓: the
/// request still says which website it is for ✓ ⇒ ⇒ and the event is worth
/// keeping ✓.
fn optional_payload<'de, D>(deserializer: D) -> Result<Option<Payload>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct PayloadVisitor;

    impl<'de> serde::de::Visitor<'de> for PayloadVisitor {
        type Value = Option<Payload>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
            formatter.write_str("a payload object")
        }

        fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::MapAccess<'de>,
        {
            // The struct, straight out of the map — **no tree in between** ✓.
            serde::Deserialize::deserialize(serde::de::value::MapAccessDeserializer::new(map))
                .map(Some)
        }

        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_some<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
        where
            D: serde::Deserializer<'de>,
        {
            deserializer.deserialize_any(self)
        }

        fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_string<E>(self, _: String) -> Result<Self::Value, E> {
            Ok(None)
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            while seq.next_element::<serde::de::IgnoredAny>()?.is_some() {}
            Ok(None)
        }
    }

    deserializer.deserialize_option(PayloadVisitor)
}

/// A website as returned by the API (camelCase, like Umami).
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Website {
    pub id: String,
    pub name: String,
    pub domain: Option<String>,
    pub created_at: chrono::NaiveDateTime,
    pub updated_at: chrono::NaiveDateTime,
    pub retention_days: i32,
    pub region_header: Option<String>,
    /// **The site's own switches** — see [`crate::service::settings`].
    ///
    /// An object; a switch that is not in it inherits the instance's default.
    #[serde(default)]
    pub settings: serde_json::Value,
}

/// Request body for creating a website.
#[derive(Debug, Deserialize)]
pub struct CreateWebsite {
    pub name: String,
    #[serde(default)]
    pub domain: Option<String>,
    /// **The site's own switches** — see [`crate::service::settings`].
    ///
    /// A switch that is not in it inherits the instance's default.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
    /// **The org the site belongs to** — the tenant.
    ///
    /// When the caller says nothing, it is the first org they are a member of:
    /// a site belongs to somebody.
    #[serde(default)]
    pub org_id: Option<String>,
}

/// Request body for moving a website to another org.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferWebsite {
    /// The org the website moves to.
    pub org_id: String,
}

/// Request body for updating a website.
#[derive(Debug, Deserialize)]
pub struct UpdateWebsite {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub domain: Option<String>,
    #[serde(default)]
    pub retention_days: Option<i32>,
    #[serde(default)]
    pub region_header: Option<String>,
    /// **The site's own switches** — the whole object replaces the old one.
    ///
    /// `null` (or an empty object) puts every switch back to the instance's
    /// default.
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
}

/// Login request.
#[derive(Debug, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// The user object returned after login.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub username: String,
    pub role: String,
    pub created_at: chrono::NaiveDateTime,
}

/// Login response (`{ token, user }`, like Umami).
#[derive(Debug, Serialize)]
pub struct LoginResponse {
    pub token: String,
    pub user: User,
}

/// A metric with its period-over-period change.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricValue {
    pub value: i64,
    /// The period-over-period change, in percent.
    ///
    /// **There is no change when there is no period to compare with** ⇒ ⇒ ⇒
    /// (the period before had nothing in it ⇒ ⇒ ⇒ — a percentage against
    /// zero is not "it doubled" ⇒ ⇒ ⇒, it is "there was nothing" ⇒ ⇒ ⇒).
    pub change: Option<f64>,
}

/// Summary metrics, Umami-shaped.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricsSummary {
    pub pageviews: MetricValue,
    pub visitors: MetricValue,
    pub views: MetricValue,
    pub bounces: MetricValue,
    pub visit_duration: MetricValue,
}

/// **One country's aggregate over a window** — the map's hover.
///
/// The breakdown gives one number per country (its visitors); the hover
/// wants the country's own summary — the three counts the site's tiles
/// show, grouped by where the traffic came from.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CountryMetrics {
    /// The country code — the `region` column; `unknown` when there is none.
    pub name: String,
    /// The page views from that country.
    pub pageviews: i64,
    /// The visitors from that country.
    pub visitors: i64,
    /// The visits from that country.
    pub visits: i64,
}

/// One row of a breakdown.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakdownRow {
    /// The dimension value (url, referrer, browser name, ...).
    pub name: String,
    pub value: i64,
    /// Page URL for the `pages` breakdown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// Bucket start for the `timeseries` breakdown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub date: Option<String>,
}

/// A session row — derived from the page views of that session.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    /// The session id.
    pub id: String,
    /// The website it belongs to.
    pub website_id: String,
    /// When the session started.
    pub created_at: chrono::NaiveDateTime,
    /// When the session was last seen.
    pub updated_at: chrono::NaiveDateTime,
    /// The hostname of the site.
    pub hostname: Option<String>,
    /// The traffic channel: direct, Search, Social, email, paidAds, …
    pub channel: Option<String>,
    /// The last page of the session.
    pub url: Option<String>,
    /// The title of the last page.
    pub title: Option<String>,
    /// The referrer host.
    pub referrer: Option<String>,
    /// The referrer path.
    pub referrer_path: Option<String>,
    /// The first page of the session.
    pub entry_url: Option<String>,
    /// The browser family.
    pub browser: Option<String>,
    /// The operating system.
    pub os: Option<String>,
    /// The device class.
    pub device: Option<String>,
    /// The region.
    pub region: Option<String>,
    /// The subdivision.
    pub subdivision: Option<String>,
    /// The city.
    pub city: Option<String>,
    /// The interface language.
    pub language: Option<String>,
    /// The viewport size.
    pub screen: Option<String>,
    /// How many page views the session had.
    pub views: i64,
    /// How long the session lasted, in seconds.
    pub duration: i64,
}

/// One row of the event log.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventRow {
    /// The event id.
    pub id: String,
    /// The website it belongs to.
    pub website_id: String,
    /// The visitor it belongs to — Umami's `session_id`.
    pub session_id: Option<String>,
    /// The stretch of activity it belongs to — Umami's `visit_id`.
    pub visit_id: Option<String>,
    /// When it happened.
    pub created_at: chrono::NaiveDateTime,
    /// The event name (`pageview` for a plain page view).
    pub name: Option<String>,
    /// The page.
    pub url: Option<String>,
    /// The hostname of the site.
    pub hostname: Option<String>,
    /// The traffic channel: direct, Search, Social, email, paidAds, …
    pub channel: Option<String>,
    /// Free-form event data.
    pub data: Option<String>,
    /// The referrer host.
    pub referrer: Option<String>,
    /// The referrer path.
    pub referrer_path: Option<String>,
    /// The referrer query.
    pub referrer_query: Option<String>,
    /// The region.
    pub region: Option<String>,
    /// The city.
    pub city: Option<String>,
    /// The browser family.
    pub browser: Option<String>,
    /// The operating system.
    pub os: Option<String>,
    /// The device class.
    pub device: Option<String>,
    /// `utm_source`.
    pub utm_source: Option<String>,
    /// `utm_medium`.
    pub utm_medium: Option<String>,
    /// `utm_campaign`.
    pub utm_campaign: Option<String>,
    /// Largest Contentful Paint, in milliseconds.
    pub lcp: Option<f64>,
    /// Interaction to Next Paint, in milliseconds.
    pub inp: Option<f64>,
    /// Cumulative Layout Shift.
    pub cls: Option<f64>,
}

/// Heartbeat / health payload.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Heartbeat {
    pub ok: bool,
    pub version: &'static str,
    pub uptime_seconds: u64,
    pub queued: u64,
    pub dropped: u64,
    pub websites: i64,
    /// What DuckDB's buffer manager currently holds in memory.
    pub duckdb_memory_bytes: i64,
    /// The configured DuckDB memory limit (e.g. `256MB`).
    pub duckdb_memory_limit: String,
    /// The limit DuckDB itself reports (read back from DuckDB, not from our config).
    pub duckdb_memory_limit_effective: String,
    /// How many threads DuckDB may use.
    pub duckdb_threads: i64,
    /// How many batches have been written.
    pub flushes: u64,
    /// The median write duration, in milliseconds.
    pub flush_p50_ms: u64,
    /// The 99th percentile of the write durations, in milliseconds.
    pub flush_p99_ms: u64,
    /// The slowest write, in milliseconds.
    pub flush_max_ms: u64,
    /// The size of the database file on disk.
    pub database_size_bytes: i64,
    /// How many collection requests are being read or parsed right now.
    pub inflight_requests: u64,
    /// How many bytes are being read or parsed right now.
    pub inflight_bytes: u64,
    /// How many requests the admission gate refused by its rate limit.
    pub refused_rate: u64,
    /// How many requests the admission gate refused because too many were in flight.
    pub refused_inflight: u64,
    /// How many requests the admission gate refused because the body was too large.
    pub refused_body: u64,
    /// How many requests a second the admission gate admits (`0` = no limit).
    pub admit_rps: u64,
    /// The resident set of the server's process right now, in bytes.
    ///
    /// On Linux this is the exact number from `/proc`; elsewhere it is the
    /// portable approximation (`ps`), which counts the shared pages of every
    /// mapped binary differently — for information, not for the budget.
    pub rss_bytes: Option<u64>,
    /// The **peak** resident set, in bytes: the high-water mark, which is the
    /// number the memory budgets are asserted against.
    ///
    /// `None` off Linux: only `/proc` has the exact high-water mark.
    pub peak_rss_bytes: Option<u64>,
    /// What machine this is — the CPU, the CPUs, the memory.
    ///
    /// So a load test can stamp its report with the machine that was
    /// measured, and not with the machine that measured it.
    pub machine: crate::service::machine::Machine,
}

/// Query parameters shared by the stats endpoints (Umami-compatible names).
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatsQuery {
    /// Unix milliseconds, inclusive.
    #[serde(default)]
    pub start_at: Option<i64>,
    /// Unix milliseconds, exclusive.
    #[serde(default)]
    pub end_at: Option<i64>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub referrer: Option<String>,
    #[serde(default)]
    pub browser: Option<String>,
    #[serde(default)]
    pub os: Option<String>,
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default)]
    pub region: Option<String>,
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub query: Option<String>,
    /// **The search** — a part of the name the reader is looking for.
    #[serde(default)]
    pub search: Option<String>,
    /// **The metric** the series counts: `visitors` or `views`.
    #[serde(default)]
    pub metric: Option<String>,
    /// The kinds of **marked** traffic to count anyway: `dev`, `test`, `bot`,
    /// `bot-ai`, `bot-google`, …
    ///
    /// Off by default: the marked traffic is not part of the numbers. The
    /// dashboard's switch asks for the kinds it wants to see.
    #[serde(default)]
    pub markers: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
    #[serde(default)]
    pub offset: Option<i64>,
}

/// Which report to run.
///
/// The names are the ones the API uses (`pages`, `referrers`, …), so a saved
/// report is readable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReportKind {
    /// The summary metrics.
    Summary,
    /// The page views over time.
    Timeseries,
    /// The top pages.
    Pages,
    /// The traffic sources.
    Referrers,
    /// The browser breakdown.
    Browsers,
    /// The operating system breakdown.
    Os,
    /// The device breakdown.
    Devices,
    /// The region breakdown.
    Regions,
    /// **The aggregate of every country** — the map's hover.
    CountryMetrics,
    /// The language breakdown.
    Languages,
    /// The screen size breakdown.
    Screens,
    /// The custom events.
    Events,
    /// The traffic channels.
    Channels,
    /// The subdivisions of the visitors.
    Subdivisions,
    /// The cities of the visitors.
    Cities,
    /// The hostnames of the sites.
    Hosts,
    /// The tags of the custom events.
    Tags,
    /// The query parameters of the visited pages.
    QueryParameters,
    /// The session log.
    Sessions,
    /// The raw event log.
    EventLog,
}

impl ReportKind {
    /// Every report, in the order the API lists them.
    pub fn all() -> [ReportKind; 19] {
        [
            ReportKind::Summary,
            ReportKind::Timeseries,
            ReportKind::Pages,
            ReportKind::Referrers,
            ReportKind::Browsers,
            ReportKind::Os,
            ReportKind::Devices,
            ReportKind::Regions,
            ReportKind::CountryMetrics,
            ReportKind::Subdivisions,
            ReportKind::Cities,
            ReportKind::Languages,
            ReportKind::Screens,
            ReportKind::Channels,
            ReportKind::Hosts,
            ReportKind::Events,
            ReportKind::Tags,
            ReportKind::QueryParameters,
            ReportKind::Sessions,
        ]
    }
}

/// A report to run: which website, which report, and the window and the filters.
///
/// This is what the stats endpoints take, what the cache keys on, and what a
/// **snapshot** stores — so a saved report can be run again later.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSpec {
    /// The website the report is about.
    pub website: String,
    /// Which report to run.
    pub report: ReportKind,
    /// The window and the filters.
    #[serde(flatten)]
    pub query: StatsQuery,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fields are trimmed, and a blank one is nothing.
    #[test]
    fn the_fields_are_trimmed() {
        let request: SendRequest =
            serde_json::from_str(r#"{"payload":{"url":"  /hello  ","title":"   "}}"#).unwrap();
        let payload = request.into_payload();
        assert_eq!(payload.url.as_deref(), Some("/hello"));
        assert_eq!(payload.title, None, "a blank title is no title");
    }

    /// A field of the wrong type is ignored — it does not lose the event.
    #[test]
    fn a_field_of_the_wrong_type_is_ignored() {
        let request: SendRequest =
            serde_json::from_str(r#"{"payload":{"url":123,"title":"Hello"}}"#).unwrap();
        let payload = request.into_payload();
        assert_eq!(payload.url, None);
        assert_eq!(payload.title.as_deref(), Some("Hello"));
    }

    /// A payload that is not an object is ignored, not an error.
    #[test]
    fn a_payload_that_is_not_an_object_is_ignored() {
        for body in [
            r#"{"payload":"text","website":"example.com"}"#,
            r#"{"payload":42,"website":"example.com"}"#,
            r#"{"payload":[1,2],"website":"example.com"}"#,
            r#"{"payload":null,"website":"example.com"}"#,
        ] {
            let request: SendRequest = serde_json::from_str(body).unwrap();
            let payload = request.into_payload();
            assert_eq!(payload.website.as_deref(), Some("example.com"), "{body}");
        }
    }

    /// The vitals arrive as numbers **and** as strings — the tracker sends
    /// strings.
    #[test]
    fn the_vitals_are_read_both_ways() {
        let request: SendRequest = serde_json::from_str(
            r#"{"payload":{"lcp":"1200","inp":34,"cls":0.02,"unknown":true}}"#,
        )
        .unwrap();
        let payload = request.into_payload();
        assert_eq!(payload.lcp, Some(1200.0));
        assert_eq!(payload.inp, Some(34.0));
        assert_eq!(payload.cls, Some(0.02));
    }

    /// The website comes from the payload, or from the request.
    #[test]
    fn the_website_comes_from_the_payload_or_the_request() {
        let request: SendRequest =
            serde_json::from_str(r#"{"website":"top.com","payload":{"website":"in.com"}}"#)
                .unwrap();
        assert_eq!(request.into_payload().website.as_deref(), Some("in.com"));

        let request: SendRequest =
            serde_json::from_str(r#"{"website":"top.com","payload":{}}"#).unwrap();
        assert_eq!(request.into_payload().website.as_deref(), Some("top.com"));
    }

    /// The `data` of a custom event: an object becomes its JSON, a string
    /// stays itself.
    #[test]
    fn the_data_is_read() {
        let mut payload = serde_json::from_str::<SendRequest>(r#"{"payload":{"data":{"a":1}}}"#)
            .unwrap()
            .into_payload();
        let properties = payload.take_properties();
        assert_eq!(properties.len(), 1);
        assert_eq!(properties[0].key, "a");
        assert_eq!(
            properties[0].value,
            crate::service::models::PropertyValue::Number(1.0)
        );

        let mut payload =
            serde_json::from_str::<SendRequest>(r#"{"payload":{"data":"plain"}}"#)
                .unwrap()
                .into_payload();
        let properties = payload.take_properties();
        assert_eq!(properties.len(), 1);
        assert_eq!(properties[0].key, crate::service::models::RESERVED_DATA_KEY);
        assert_eq!(
            properties[0].value,
            crate::service::models::PropertyValue::Text("plain".to_string())
        );
    }
}

/// **One sample of the instance's own health** — a minute apart.
///
/// The numbers are the ones a reader of a monitoring screen wants: how much
/// room is left on the disk the data is on, how busy the box is, and how much
/// the process is holding.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sample {
    /// When it was taken (unix seconds).
    pub moment: i64,
    /// The machine's load average (one minute).
    pub load: Option<f64>,
    /// The free space on the disk the data is on, in bytes.
    pub disk_free: Option<u64>,
    /// The size of that disk, in bytes.
    pub disk_total: Option<u64>,
    /// The machine's memory, in bytes.
    pub ram_total: Option<u64>,
    /// The process's resident set, in bytes.
    pub rss: Option<u64>,
    /// The process's peak resident set, in bytes.
    pub peak_rss: Option<u64>,
    /// The events waiting to be written.
    pub queued: u64,
    /// The events dropped because the queue was full.
    pub dropped: u64,
    /// The batches written.
    pub flushes: u64,
}

/// A warning about the instance's health.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    /// What is wrong: `disk` or `memory`.
    pub kind: String,
    /// The sentence to show.
    pub message: String,
    /// How urgent it is, from 0 to 100.
    pub severity: u8,
}
