-- **The turn view** —— 一轮一行。
--
-- **它是个视图，不是表**：所以它**不占字节**，也**永不过期**
-- （表里的数是抄过来的，视图里的数是当下算出来的）。
--
--     SELECT * FROM agent_turn ORDER BY calls DESC LIMIT 10;
--
-- ⇒ ⇒ **一轮是一组行，不是一行**（属主的原话：「一次 turn 应该不止改一个
-- ⇒ ⇒ 文件吧？可能会有多次修改吧」）—— 所以这一行是**派生**出来的：
-- ⇒ ⇒ 时长 · 调用数 · token · **改过的文件数组**。
--
-- ⇒ ⇒ **身份是源自己的**：`turn_id` 是 Claude Code 的 interaction、
-- ⇒ ⇒ Codex 的 `turn_context.turn_id`、OpenCode 与 Pi 的用户消息 id ——
-- ⇒ ⇒ **没有一个 id 是我们编的**。
--
-- ⇒ ⇒ **代价**：每次问一次算一次（今天的语料 17 ms）。
-- ⇒ ⇒ 语料大十倍以后可以落成表（今天量过：**5,059 行 · 0.31 MB**）。

CREATE OR REPLACE VIEW agent_turn AS
SELECT
    e.producer,
    e.session_id,
    e.turn_id,
    min(e.ts) AS started_at,
    max(e.ts) AS ended_at,
    epoch(max(e.ts) - min(e.ts)) AS span_s,
    count(*) AS rows,
    count(*) FILTER (WHERE e.kind = 'tool_call') AS calls,
    count(*) FILTER (WHERE e.kind = 'message') AS messages,
    count(*) FILTER (WHERE e.status = 'failed') AS failed,
    count(*) FILTER (WHERE e.status = 'blocked_by_user') AS refused,
    sum(e.usage_input_tokens) AS input_tokens,
    sum(e.usage_output_tokens) AS output_tokens,
    -- **the files it touched** —— 一轮常常改很多个文件，所以是**数组**
    list_sort(list(DISTINCT e.in_file)
              FILTER (WHERE e.in_file IS NOT NULL AND e.in_file <> '')) AS files
FROM agent_event e
WHERE e.turn_id IS NOT NULL AND e.turn_id <> ''
GROUP BY 1, 2, 3;
