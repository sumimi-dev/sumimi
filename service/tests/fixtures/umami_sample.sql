-- **Umami's rows — a fixed sample.**
--
-- The migration reads somebody else's database: Umami's PostgreSQL. ⇒ ⇒ ⇒ The
-- sample of that database has to be **a fixed file** ⇒ ⇒ ⇒ — the rows below
-- are the same on every machine and every run ⇒ ⇒ ⇒ — so that the answer of
-- the migration can be compared with itself ⇒ ⇒ ⇒.
--
-- **The tables are the ones the product makes** (`service/src/migrate.rs`,
-- `read_umami`): the source is read into DuckDB's own tables first ⇒ ⇒ ⇒ —
-- `umami_source_website_event`, `umami_source_session` and
-- `umami_source_event_data` ⇒ ⇒ ⇒ — and the shape script reads those ⇒ ⇒ ⇒.
--
-- **The columns and their types are Umami v2's own** (`\d website_event` of
-- umami v2.20.2) ⇒ ⇒ ⇒ — `created_at` is a timestamp, `event_id` is a uuid,
-- `number_value` is a decimal ⇒ ⇒ ⇒ — so the sample is the shape the product
-- really meets ⇒ ⇒ ⇒.

CREATE OR REPLACE TEMP TABLE umami_source_website_event AS
SELECT * FROM (VALUES
    -- **The first visit** — two page views, an hour apart.
    ('11111111-1111-4111-8111-111111111111'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     '33333333-3333-4333-8333-333333333333'::UUID,
     '44444444-4444-4444-8444-444444444444'::UUID,
     TIMESTAMP '2026-03-01 10:00:00',
     '/one', '?utm_source=news', 'The first page',
     'news.ycombinator.com', '/item', '?id=1', 'example.com',
     'news', 'social', 'spring', NULL, NULL,
     'gclid-1', NULL, NULL, NULL, 'fat-1', NULL,
     1, NULL, NULL),
    ('22222222-2222-4222-8222-222222222222'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     '33333333-3333-4333-8333-333333333333'::UUID,
     '44444444-4444-4444-8444-444444444444'::UUID,
     TIMESTAMP '2026-03-01 11:00:00',
     '/two', NULL, 'The second page',
     'news.ycombinator.com', NULL, NULL, 'example.com',
     NULL, NULL, NULL, NULL, NULL,
     NULL, NULL, NULL, NULL, NULL, NULL,
     1, NULL, NULL),
    -- **The second visit** — one page view, another session.
    ('33333333-3333-4333-8333-333333333333'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     '55555555-5555-4555-8555-555555555555'::UUID,
     '66666666-6666-4666-8666-666666666666'::UUID,
     TIMESTAMP '2026-03-01 12:00:00',
     '/three', NULL, 'The third page',
     NULL, NULL, NULL, 'example.com',
     NULL, NULL, NULL, NULL, NULL,
     NULL, NULL, NULL, NULL, NULL, NULL,
     1, NULL, NULL)
) AS t(event_id, website_id, visit_id, session_id, created_at,
       url_path, url_query, page_title,
       referrer_domain, referrer_path, referrer_query, hostname,
       utm_source, utm_medium, utm_campaign, utm_content, utm_term,
       gclid, fbclid, msclkid, ttclid, li_fat_id, twclid,
       event_type, event_name, tag);

CREATE OR REPLACE TEMP TABLE umami_source_session AS
SELECT * FROM (VALUES
    ('44444444-4444-4444-8444-444444444444'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     'Firefox', 'macOS', 'desktop', '1920x1080', 'en-US',
     'DE', 'Berlin', 'Berlin',
     TIMESTAMP '2026-03-01 10:00:00', NULL),
    ('66666666-6666-4666-8666-666666666666'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     'Chrome', 'Windows', 'mobile', '390x844', 'de-DE',
     'FR', 'Ile-de-France', 'Paris',
     TIMESTAMP '2026-03-01 12:00:00', 'user-1')
) AS t(session_id, website_id, browser, os, device, screen, language,
       country, region, city, created_at, distinct_id);

CREATE OR REPLACE TEMP TABLE umami_source_event_data AS
SELECT * FROM (VALUES
    ('99999999-9999-4999-8999-999999999991'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     '11111111-1111-4111-8111-111111111111'::UUID,
     'plan', 'pro', NULL, NULL, 1,
     TIMESTAMP '2026-03-01 10:00:00'),
    ('99999999-9999-4999-8999-999999999992'::UUID,
     'aaaaaaaa-1111-4111-8111-111111111111'::UUID,
     '11111111-1111-4111-8111-111111111111'::UUID,
     'amount', NULL, 12.5, NULL, 2,
     TIMESTAMP '2026-03-01 10:00:00')
) AS t(event_data_id, website_id, website_event_id, data_key,
       string_value, number_value, date_value, data_type, created_at);
