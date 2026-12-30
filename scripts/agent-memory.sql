-- **The memory function** —— 在索引里找东西。
--
-- **它今天直接扫。** 明天用 Tantivy：**换的是这一段，不是调用它的地方。**
--
--     SELECT * FROM agent_search('failed migration');
--
-- ⇒ ⇒ 调用的形状（参数名 · 返回的列）是**契约**，两端都得照它写。
-- ⇒ ⇒ 今天这一版是扫（逐行 strpos），明天那一版是倒排 —— **接口不动**。
--
-- **它找什么** —— 索引里说过的话。四段都在（说 · 想 · 问 · 答），
-- 由 `scope` 决定看哪几段：
--
-- | scope | 看哪几段 | 像 ctx 的 |
-- |---|---|---|
-- | `all` | 四段 + 命令行 + 工具的描述 | `--content-scope all` |
-- | `transcript` | 说 · 想 | `--content-scope transcript` |
-- | `calls` | 问（工具的入参 + 命令行 + 描述） | `--content-scope calls` |
-- | `outputs` | 答（工具的结果） | `--content-scope outputs` |
--
-- ⇒ ⇒ **命令行在 `in_cmd` 列，不在 body 里** —— 所以 `calls` 这一档
-- ⇒ ⇒ 把它算进去，否则「那条跑挂的命令」永远搜不到。
--
-- **它怎么排** —— 今天没有 BM25，只有两条：
-- 命中词多的排前面（`hits`），同分时新的排前面（`ts`）。
-- `score` 是**段权重**（像 ctx 那样：说的话 1.0 · 想的 0.9 · 问的 0.8 · 答的 0.6）。
-- ⇒ ⇒ **明天换成 BM25 时，`score` 的意思会变**（那时是检索分），
-- ⇒ ⇒ 但**列还在、顺序还在、命中还在** —— 调用的地方不用改。
--
-- **缺席即未知** —— 找不到就是找不到（没有行），不拿相似的话凑。

CREATE OR REPLACE MACRO agent_search(
    q                   VARCHAR,          -- the words, space separated
    n                   INTEGER := 20,   -- how many hits
    scope               VARCHAR := 'all',
    since               TIMESTAMP := NULL,
    until               TIMESTAMP := NULL,
    producer_filter     VARCHAR := NULL,
    session_filter      VARCHAR := NULL,
    file_filter         VARCHAR := NULL,
    primary_only        BOOLEAN := false
) AS TABLE
WITH terms AS (
    -- **the words** —— 空的不要
    SELECT lower(trim(w)) AS term
    FROM unnest(string_split(q, ' ')) AS t(w)
    WHERE trim(w) <> ''
),
rows AS MATERIALIZED (
    -- **the hay** —— 每行按 scope 取出该看的那几段（原文与小写各一份）
    SELECT
        e.producer, e.session_id, e.src_id, e.kind, e.type, e.status,
        e.turn_id, e.ts, e.tool_name, e.in_file, e.agent_id,
        split_part(e.body, chr(31), 1) AS s1,
        split_part(e.body, chr(31), 2) AS s2,
        split_part(e.body, chr(31), 4) AS s4,
        -- **问** —— 工具的入参 + 命令行 + 工具自己的描述
        split_part(e.body, chr(31), 3)
          || coalesce(e.in_cmd, '') || coalesce(e.in_desc, '') AS asked,
        CASE scope
            WHEN 'transcript' THEN split_part(e.body, chr(31), 1) || ' ' || split_part(e.body, chr(31), 2)
            WHEN 'calls'      THEN split_part(e.body, chr(31), 3) || ' '
                                || coalesce(e.in_cmd, '') || ' ' || coalesce(e.in_desc, '')
            WHEN 'outputs'    THEN split_part(e.body, chr(31), 4)
            ELSE e.body || ' ' || coalesce(e.in_cmd, '') || ' ' || coalesce(e.in_desc, '')
        END AS hay,
        lower(CASE scope
            WHEN 'transcript' THEN split_part(e.body, chr(31), 1) || ' ' || split_part(e.body, chr(31), 2)
            WHEN 'calls'      THEN split_part(e.body, chr(31), 3) || ' '
                                || coalesce(e.in_cmd, '') || ' ' || coalesce(e.in_desc, '')
            WHEN 'outputs'    THEN split_part(e.body, chr(31), 4)
            ELSE e.body || ' ' || coalesce(e.in_cmd, '') || ' ' || coalesce(e.in_desc, '')
        END) AS low
    FROM agent_event e
    WHERE (since IS NULL OR e.ts >= since)
      AND (until IS NULL OR e.ts <= until)
      AND (producer_filter IS NULL OR e.producer = producer_filter)
      AND (session_filter IS NULL OR e.session_id = session_filter)
      AND (file_filter IS NULL OR e.in_file = file_filter)
      AND (NOT primary_only OR coalesce(e.agent_id, '') = '')
),
cand AS (
    -- **the candidates** —— 先用便宜的整行匹配把大部分行筛掉
    SELECT r.*
    FROM rows r
    WHERE EXISTS (SELECT 1 FROM terms t WHERE strpos(r.low, t.term) > 0)
)
SELECT
    c.producer,
    c.session_id,
    c.src_id,
    c.kind,
    c.type,
    c.status,
    c.turn_id,
    c.ts,
    c.tool_name,
    c.in_file,
    -- **how many words hit** —— 命中得越多越是那一段
    (SELECT count(*) FROM terms t WHERE strpos(c.low, t.term) > 0) AS hits,
    -- **the weighted score** —— 说的话最重，答的最轻（像 ctx 的内容权重）
    (SELECT count(*) FROM terms t WHERE scope IN ('all','transcript')
       AND strpos(lower(c.s1), t.term) > 0) * 1.0
  + (SELECT count(*) FROM terms t WHERE scope IN ('all','transcript')
       AND strpos(lower(c.s2), t.term) > 0) * 0.9
  + (SELECT count(*) FROM terms t WHERE scope IN ('all','calls')
       AND strpos(lower(c.asked), t.term) > 0) * 0.8
  + (SELECT count(*) FROM terms t WHERE scope IN ('all','outputs')
       AND strpos(lower(c.s4), t.term) > 0) * 0.6 AS score,
    -- **the snippet** —— 命中处前后的一截（尾部的空白去掉）
    rtrim(replace(substr(
        CASE scope
            WHEN 'transcript' THEN c.s1 || ' ' || c.s2
            WHEN 'calls'      THEN c.asked
            WHEN 'outputs'    THEN c.s4
            ELSE c.hay
        END,
        greatest(1, coalesce((
            SELECT min(strpos(c.low, t.term))
            FROM terms t WHERE strpos(c.low, t.term) > 0
        ), 1) - 80),
        240
    ), chr(31), ' ')) AS snippet
FROM cand c
ORDER BY score DESC, hits DESC, c.ts DESC, c.src_id, c.kind
LIMIT n;
