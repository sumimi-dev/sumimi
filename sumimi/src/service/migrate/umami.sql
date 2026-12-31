-- **Umami's PostgreSQL becomes our shape.**
--
-- The rows are read **through DuckDB's postgres extension** — the product's own
-- engine asks the database directly, so there is no `psql`, no CSV pipe and no
-- second tool.
--
-- **The mapping is the same one the reference implementation's own SQL does**,
-- written out here:
--
-- * the visitor's dimensions (the browser, the country, the screen) live on
--   Umami's **session** row and on **our** event row ⇒ ⇒ the rows are joined;
-- * the geography is carried over as it is: Umami's `country` is our `region`
--   (the two-letter code) and Umami's `region` is our `subdivision` (the ISO
--   3166-2 code) ⇒ ⇒ no value is translated;
-- * the session's start is the first event of the visit ⇒ ⇒ it is worked out
--   with a window;
-- * the event's own properties (Umami's `event_data` table) move into the
--   **maps** — the same move our own v0.6 migration makes.
--
-- **The ids are ours.** The instance's half is the product's own — drawn by
-- `event_id::compose_version` — and the SQL only appends the counter, which is
-- what `compose_version` does with it. ⇒ ⇒ the ids of the imported rows are
-- the ids the product would have written itself.
--
-- The placeholders:
--
-- | | |
-- |---|---|
-- | `{umami}` | the prefix of the tables the source was read into |
-- | `{event_hex}` | the instance half of the **event** ids (20 hex characters) |
-- | `{visit_hex}` | the instance half of the **visit** ids (20 hex characters) |
-- | `{event_offset}` | the counter the imported event ids start at |
-- | `{visit_offset}` | the counter the imported visit ids start at |

WITH events AS (
    SELECT
        e.event_id,
        e.website_id::VARCHAR AS website_id,
        e.visit_id,
        CAST(e.session_id AS BLOB) AS session_id,
        CAST(e.created_at AS TIMESTAMP) AS created_at,
        e.url_path,
        e.url_query,
        e.page_title,
        e.referrer_domain,
        e.referrer_path,
        e.referrer_query,
        e.hostname,
        e.utm_source,
        e.utm_medium,
        e.utm_campaign,
        e.utm_content,
        e.utm_term,
        e.gclid,
        e.fbclid,
        e.msclkid,
        e.ttclid,
        e.li_fat_id,
        e.twclid,
        CASE e.event_type
            WHEN 1 THEN 'pageview'
            WHEN 2 THEN 'event'
            ELSE 'pageview'
        END AS event_type,
        e.event_name,
        e.tag,
        -- **The visitor's dimensions**, from Umami's session table.
        s.browser,
        s.os,
        s.device,
        s.screen,
        s.language,
        s.distinct_id,
        -- **Umami's country is our region** (the two-letter code), and Umami's
        -- region is our subdivision (the ISO 3166-2 code) ⇒ ⇒ the values are
        -- carried over as they are.
        s.country AS region,
        s.region AS subdivision,
        s.city,
        -- **The session's start** — the first event of that visit.
        CAST(min(e.created_at) OVER (PARTITION BY e.visit_id) AS TIMESTAMP) AS session_start
    FROM {umami}_website_event e
    LEFT JOIN {umami}_session s
           ON s.session_id = e.session_id
),

-- **The properties of an event** — Umami's own table, one row per property.
--
-- ⇒ ⇒ The map is built the way our own migration builds it: the value's own
-- column says its type, and the one that holds the value is the one that is
-- not null.
properties AS (
    SELECT
        website_event_id AS event_id,
        CASE WHEN count(string_value) > 0
             THEN map_from_entries(list({key: data_key, value: string_value})
                                   FILTER (WHERE string_value IS NOT NULL))
        END AS string_map,
        CASE WHEN count(number_value) > 0
             THEN map_from_entries(list({key: data_key, value: number_value})
                                   FILTER (WHERE number_value IS NOT NULL))
        END AS number_map,
        CASE WHEN count(date_value) > 0
             THEN map_from_entries(list({key: data_key, value: date_value})
                                   FILTER (WHERE date_value IS NOT NULL))
        END AS date_map
    FROM {umami}_event_data
    GROUP BY website_event_id
),

numbered AS (
    SELECT
        e.*,
        row_number() OVER (ORDER BY e.created_at, e.event_id) + {event_offset} AS event_counter,
        p.string_map,
        p.number_map,
        p.date_map
    FROM events e
    LEFT JOIN properties p ON p.event_id = e.event_id
),

-- **The visits** — the counter is a space of its own (version 9), and the
-- visits are numbered by the moment they began ⇒ ⇒ the counter is dense.
visits AS (
    SELECT
        visit_id,
        row_number() OVER (ORDER BY first_seen, visit_id) + {visit_offset} AS visit_counter
    FROM (
        SELECT visit_id, min(created_at) AS first_seen
        FROM events
        GROUP BY visit_id
    )
)

SELECT
    -- **The event id** — the instance's half and the counter.
    CAST(unhex('{event_hex}' || lpad(hex(n.event_counter), 12, '0')) AS UUID) AS event_id,
    website_id,
    -- **The visit id** — the same half in the visit's own layout.
    CAST(unhex('{visit_hex}' || lpad(hex(v.visit_counter), 12, '0')) AS UUID) AS visit_id,
    -- **The visitor** — Umami's own id is sixteen bytes; ours is eight, and
    -- it is the first eight of the hash of Umami's.
    unhex(substr(md5(n.session_id::VARCHAR), 1, 16)) AS session_id,
    session_start,
    -- **Umami does not keep the address** — so ours is empty, and empty is
    -- what our schema's default is.
    '' AS ip,
    '' AS ip_prefix,
    '' AS user_agent,
    distinct_id,
    created_at,
    url_path,
    url_query,
    page_title,
    referrer_domain,
    referrer_path,
    referrer_query,
    NULL::VARCHAR AS referrer_name,
    hostname,
    NULL::VARCHAR AS channel,
    browser,
    NULL::VARCHAR AS browser_version,
    os,
    NULL::VARCHAR AS os_version,
    device,
    screen,
    language,
    region,
    subdivision,
    city,
    NULL::DOUBLE AS latitude,
    NULL::DOUBLE AS longitude,
    utm_source,
    utm_medium,
    utm_campaign,
    utm_content,
    utm_term,
    gclid,
    fbclid,
    msclkid,
    ttclid,
    li_fat_id,
    twclid,
    NULL::DOUBLE AS lcp,
    NULL::DOUBLE AS inp,
    NULL::DOUBLE AS cls,
    NULL::DOUBLE AS fcp,
    NULL::DOUBLE AS ttfb,
    event_type,
    event_name,
    tag,
    NULL::VARCHAR AS ver,
    -- **The properties** — the three maps, one per type of value.
    string_map AS props_string,
    number_map AS props_number,
    date_map AS props_date,
    -- **The flag** — the properties are on the event, so the level is 1 when
    -- there are any.
    CASE WHEN string_map IS NULL AND number_map IS NULL AND date_map IS NULL
         THEN 0 ELSE 1 END AS has_props,
    0 AS props_mask,
    -- **The old id comes along** — the revenue points at an event, and the
    -- revenue's own ids are rewritten with the same numbering.
    n.event_id AS old_event_id
FROM numbered n
JOIN visits v ON v.visit_id = n.visit_id
