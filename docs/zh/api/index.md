---
title: HTTP API —— 与 Umami v2 兼容
description: Sumimi 的每一个 HTTP 接口：请求体、响应形状、认证规则，以及每个指标到底是什么意思。
og_description: Sumimi 的每一个 HTTP 接口：请求体、响应形状、认证规则，以及每个指标到底是什么意思。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: Sumimi 的 API **与 Umami v2 兼容**：采集接口、认证流程和统计接口都照着
              Umami 的形状来，所以现成的 Umami 面板和采集器原样就能用。Sumimi 是一个独立的开源项目，
              实现的是 Umami v2 的 HTTP API；没有用到 Umami 的任何素材。
heading: HTTP API
nav: HTTP API
article: docs-body
---

## 基础 URL 与认证

所有路径都相对于服务器根路径，例如 `https://analytics.example.com`。

统计和站点管理需要一个 bearer token：

```
Authorization: Bearer <jwt>
```

刻意留成公开的接口 —— 而且只有这些 —— 是 `POST /api/send`、`POST /api/collect`、`GET /api/heartbeat` 和 `GET /sumimi.js`。其余一律默认拒
绝：没有有效 token 就只能拿到 `401`。

## 状态码与错误

| 码 | 含义 |
| --- | --- |
| `200` | 成功。 |
| `201` | 已创建（创建站点）。 |
| `204` | 已删除（删除站点）—— 没有响应体。 |
| `400` | 请求体不合法。 |
| `401` | 没有 token，或者 token 无效。 |
| `404` | 没有这个站点或资源。 |
| `409` | 这个域名已经有站点了。 |
| `500` | 服务器错误。 |

所有错误的响应体都是同一个形状：

```
{ "error": "invalid username or password", "status": 400 }
```

## 采集

::: endpoint POST /api/send
Umami v2 的采集接口。公开，不需要 token。

```
curl -X POST https://analytics.example.com/api/send \
  -H 'content-type: application/json' \
  -d '{
    "type": "event",
    "website": "3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071",
    "payload": {
      "url": "/posts/hello",
      "hostname": "blog.example.com",
      "title": "Hello",
      "referrer": "https://news.example.com/",
      "language": "en-GB",
      "screen": "1920x1080"
    }
  }'
```

`type` 这个判别字段决定这次上报算哪一类：

| `type` | 含义 |
| --- | --- |
| `event` | payload 里没有 `name` 就是一次页面浏览，有就是一次自定义事件。Umami v2 的采集器就是这个行为。 |
| `screenview` | 一次移动端屏幕浏览。 |
| `identify` | 把 `data` 挂到当前会话上。 |

站点可以写成顶层的 `website` 字段，也可以放在 `payload` 里；它的值可以是站点 id，也可以是
站点域名。payload 里带 `name` 和 `data` 对象的，记为一次自定义事件。

**你认识这个访客用的身份**放在 payload 里，字段名是 `id`（我们的）或 `distinctId`（
Umami 的）—— 你自己的用户 id、租户 id、设备 id。它**原样存下来**：这是你的
id，不是访客的 —— 访客那一侧是哈希过的（访客 id 仍然由服务端推导出来，两者分开
存）。

响应：成功是 `200`，请求体不合法或站点不存在是 `400`。
:::

::: endpoint POST /api/collect
旧的（Umami v1）采集接口：用查询参数，不用 JSON 请求体。公开，不需要 token。为
老采集器留着。

```
curl -X POST 'https://analytics.example.com/api/collect?type=event&id=3f2a...&url=/posts/hello&title=Hello&hostname=blog.example.com'
```

接受的参数：

| 参数 | 含义 |
| --- | --- |
| `id` | 站点 id。必填。 |
| `type` | `event`、`screenview` 或 `identify`。 |
| `url`、`referrer`、`hostname`、`title`、`language`、`screen` | 常见的那几个 payload 字段。 |
| `name` | 自定义事件的名字。 |
| `sessionId` | 客户端自己给的会话 id。只有看起来像 id 的时候才收 —— 字母、数字和 `-_.@:/` —— 绝不收随意的用户输入。 |
| `data` | Base64 编码的 JSON。解码后原样存。 |
:::

::: endpoint GET /api/heartbeat
存活状态和几个计数器。公开，不需要 token。

```
curl -s https://analytics.example.com/api/heartbeat
```

```
{
  "ok": true,
  "version": "0.25.0",
  "uptimeSeconds": 86400,
  "queued": 12,
  "dropped": 0,
  "websites": 3,
  "duckdbMemoryBytes": 67108864,
  "duckdbMemoryLimit": "128MB",
  "duckdbMemoryLimitEffective": "119.5 MiB",
  "duckdbThreads": 1,
  "flushes": 1042,
  "flushP50Ms": 3,
  "flushP99Ms": 18,
  "flushMaxMs": 141,
  "databaseSizeBytes": 2147483648,
  "inflightRequests": 2,
  "inflightBytes": 268,
  "refusedRate": 0,
  "refusedInflight": 0,
  "refusedBody": 0,
  "admitRps": 20000,
  "rssBytes": 210000000,
  "peakRssBytes": 274000000,
  "machine": {
    "cpu": "Intel(R) Xeon(R) CPU E5-2686 v4 @ 2.30GHz",
    "cores": 1,
    "ramBytes": 536870912,
    "ramLimitBytes": 536870912,
    "os": "linux",
    "arch": "x86_64"
  }
}
```

`queued` 是有多少事件正排在写缓冲里等着；`dropped` 统计的是因为队列溢出被丢掉的事件。`dropped`
不是零，说明服务器曾经过载，扔掉了缓冲里最老的那批事件 —— 详见 [常见问题](../faq/)。

三个 `refused*` 计数器说的是准入门挡下了什么：按速率、按同时在途太多、按请求体太大。
内存那几个数（`duckdbMemoryBytes`、`rssBytes`、`peakRssBytes`）就是 [内存那页](../memory/) 讲的东西。
:::

::: endpoint GET /api/status
实例自己的健康状况 —— 自检。数据所在的磁盘还剩多少空间、进程占着多少内存（对着
它的预算）、机器有多忙、写入器在做什么，以及**哪里不对**（用话说出来）。需要
令牌。

```
curl -s https://analytics.example.com/api/status \
  -H "Authorization: Bearer $TOKEN"
```

```
{
  "ok": true,
  "disk": { "free": 3310347165696, "total": 7998551654400, "percent": 41 },
  "memory": { "rss": 79364096, "peak": 90177536, "limit": 536870912, "percent": 14 },
  "load": { "one": 2.45, "cores": 16 },
  "writer": { "queued": 0, "dropped": 0, "flushes": 1042, "p99Ms": 18 },
  "websites": 8,
  "warnings": [],
  "thresholds": { "diskPercent": 30, "memoryPercent": 80 }
}
```

实例**每分钟给自己采一次样**，存一周。上面这些数是最近那一次的，不是等你来问
的时候才读的。

**报警是在还有余量的时候就报。**磁盘的可用空间低于 `SUMIMI_WARN_DISK_PERCENT`（默认 30%）就报警 ——
磁盘满了，实例早就停了。内存占用超过它可用内存的 `SUMIMI_WARN_MEMORY_PERCENT`（默认 80%）也报警。
:::

::: endpoint GET /api/status/samples
最近几分钟的采样 —— 默认两小时。每分钟一行：时刻、负载、磁盘、内存、写入器的计
数。

```
curl -s 'https://analytics.example.com/api/status/samples?minutes=120' \
  -H "Authorization: Bearer $TOKEN"
```
:::

## 认证

::: endpoint POST /api/login
```
curl -X POST https://analytics.example.com/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}'
```

```
{
  "token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
  "user": {
    "id": "1b2c3d4e-...",
    "username": "admin",
    "role": "admin",
    "createdAt": "2026-01-15T03:30:00"
  }
}
```

密码按 Argon2id 哈希存，校验用常数时间。用户不存在和密码不对，给出的是同一条消
息，所以这个接口不会泄露哪些用户名存在。Token 是用 HS256 签名的 JWT，有效期七
天。
:::

::: endpoint POST /api/auth/refresh
拿一个还没过期的 token 换一个新的。把当前 token 放在 `Authorization` 头里发过来。

```
curl -X POST https://analytics.example.com/api/auth/refresh \
  -H "authorization: Bearer $TOKEN"
```

返回的形状跟 `/api/login` 一样。
:::

::: endpoint GET /api/me
当前登录的用户。

```
curl -s https://analytics.example.com/api/me \
  -H "authorization: Bearer $TOKEN"
```

```
{ "id": "1b2c3d4e-...", "username": "admin", "role": "admin" }
```
:::

## 站点

::: endpoint GET /api/websites
列出全部站点，最新的在最前面。需要 token。

```
curl -s https://analytics.example.com/api/websites \
  -H "authorization: Bearer $TOKEN"
```

```
[
  {
    "id": "3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071",
    "name": "My Blog",
    "domain": "blog.example.com",
    "createdAt": "2026-01-15T03:30:00",
    "updatedAt": "2026-01-15T03:30:00",
    "retentionDays": 365,
    "regionHeader": null,
    "settings": {}
  }
]
```
:::

::: endpoint POST /api/websites
```
curl -X POST https://analytics.example.com/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}'
```

`name` 必填，不能为空。`domain` 可选，必须唯一；新建的站点沿用服务器默认的保留窗口和区
域头设置。

```
201 Created
{
  "id": "3f2a1b4c-...",
  "websiteId": "3f2a1b4c-...",
  "name": "My Blog",
  "domain": "blog.example.com",
  "createdAt": "2026-01-15T03:30:00",
  "updatedAt": "2026-01-15T03:30:00",
  "retentionDays": 365,
  "settings": {}
}
```

`settings` 是这个站自己的一组开关 —— 站点对实例默认值的逐项覆盖。它总在响应里，站点什
么都没设的时候就是空的。**没出现**的开关沿用实例默认值，所以只写你想改的那
几个；`null` 与不写一样。开关的名字是 `store_raw`、`store_titles`、`store_referrer_path`、`store_referrer_query`、`keep_query`、`store_click_ids`、`store_coordinates`、`store_web_vitals`、
`store_session_start`、`store_language`、`store_screen` 和 `session_scope` —— 服务器不认识的开关名会被 `400` 挡掉。

```
# 一个不存原始地址也不存页面标题的站点
curl -X POST https://analytics.example.com/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","settings":{"store_raw":false,"store_titles":false}}'
```

这个域名已经有站点了就返回 `409`。
:::

::: endpoint GET /api/websites/:id
单个站点，包含它的数据保留设置。

```
curl -s https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H "authorization: Bearer $TOKEN"
```

返回的对象形状跟列表接口一样。
:::

::: endpoint PUT /api/websites/:id
改一个站点。每个字段都可省略，省略的字段保持原值。

```
curl -X PUT https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com","retentionDays":90,"regionHeader":"CF-IPCountry"}'
```

`retentionDays` 是 `0` 表示「永久保留」。`regionHeader` 写的是承载区域码的那个请求头；不写就保持当前
设置。填 `null` 并不会清掉它 —— 那个头还按原来的来。`settings` 是**整个替换**那组开关
：发 `{}` 或 `null` 就把每一个开关都放回实例默认值。
:::

::: endpoint DELETE /api/websites/:id
删掉一个站点，连同它全部的会话和事件。

```
curl -X DELETE https://analytics.example.com/api/websites/3f2a1b4c-... \
  -H "authorization: Bearer $TOKEN"
```

成功是 `204 No Content`，没有这个站点是 `404`。
:::

## 统计

所有统计接口收同样的查询参数，返回同样的分解形状。

### 查询参数

| 参数 | 类型 | 含义 |
| --- | --- | --- |
| `startAt` | unix 毫秒 | 窗口起点，含。默认是 7 天前。 |
| `endAt` | unix 毫秒 | 窗口终点，不含。默认是此刻。 |
| `url`、`referrer`、`browser`、`os`、`device`、`region` | 字符串 | 维度过滤。空值会被忽略。 |
| `limit` | 整数 | 分解和列表接口最多返回多少行。默认 50，上限 1000。 |
| `offset` | 整数 | 跳过多少行，用于翻页。 |
| `event` | 字符串 | 按事件名过滤。事件分解和事件列表都收。 |
| `query` | 字符串 | 对事件数据做子串过滤。只有事件列表收。 |
| `markers` | 字符串 | 要照样算进去的**被标记**流量，逗号分隔 —— `dev`、`test`、`bot-ai`、`bot-se`、`bot-social`、`bot-other`。被标记的流量**默认不计入**这些数字，所以要靠这个参数把它放进来。一个组算它里面所有的种类（`bot-ai` 覆盖 OpenAI · Anthropic · Perplexity · Apple）；服务器不认识的名称什么都不算。 |

每个响应都带 `x-sumimi-query-ms`：服务器自己那件事做了多少毫秒。它在干活的地方量，所以两个引擎
是同一把尺子量的 —— 而且它是响应头，答案的形状一点没变。

读取只能看到已经提交的数据，提交每 `SUMIMI_FLUSH_INTERVAL_SECS` 秒发生一次（默认两秒）。所以刚采集到的
一次页面浏览可能要过几秒才出现。

### 指标的含义

pageviews

页面浏览总数。

visitors

独立访客数，用一个不可逆的 id 计数，这个 id

跨天稳定

（Umami 叫

session_id

）。「独立」指的是在请求的那个窗口内独立；同一个访客出现在两个不同的日子，就在
各自出现的那个窗口里各算一次。只有自定义事件、没有任何别的事件的访客

不算

—— 这是 Umami 的规则，两边一样。

views

会话（访问）数。没有页面浏览的访问

不算

，理由同上。

bounces

只有一次页面浏览的会话。

visitDuration

平均会话时长，单位是秒。

这些定义只有一处：服务器和 [CLI](../cli/) 跑的是同一段查询代码、对着同一套表结构，所以同
一个指标从 API 读和从命令行读，意思完全一样。这些数字是一致出来的，不是约定出
来的。

::: endpoint GET /api/websites/:id/stats
汇总指标，每个都带一个跟同样长的上一窗口相比的变化。

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../stats?startAt=1767225600000&endAt=1767830400000' \
  -H "authorization: Bearer $TOKEN"
```

```
{
  "pageviews":    { "value": 1523, "change": 12.4 },
  "visitors":     { "value":  842, "change":  8.1 },
  "views":        { "value":  611, "change":  4.9 },
  "bounces":      { "value":  233, "change": -2.3 },
  "visitDuration":{ "value":   84, "change":  1.2 }
}
```
:::

::: endpoint GET /api/websites/:id/stats/metrics
和 `/stats` 一样的指标，但环比的变化一律报成零。响应形状完全相同：每个指标都是一个
`{value, change}` 对象。
:::

::: endpoint GET /api/websites/:id/stats/timeseries
页面浏览随时间的变化：窗口不超过两天按小时分桶，更长就按天。

```
[
  { "name": "2026-01-15T00:00:00Z", "value": 41, "date": "2026-01-15T00:00:00Z" },
  { "name": "2026-01-15T01:00:00Z", "value": 38, "date": "2026-01-15T01:00:00Z" }
]
```
:::

::: endpoint GET /api/websites/:id/stats/<名字>
每一项分解都是自己的路径 —— 没有通配的那一种 —— 它们是 `pages`、`referrers`、`browsers`、`os`、`devices`
、`regions`、`subdivisions`、`cities`、`languages`、`screens`、`channels`、`hosts`、`events`、`tags`、`query-parameters` 和 `urls`。**渠道**
说的是这次访问从哪儿来：direct、search、social、email、paidAds、referral、
affiliate、sms、llm、shopping 或 video。它在事件被采集的时候就算出来一次，跟事
件一起存下 —— 所以报表不用每次都从 referrer 里猜。**查询参数**是被访问页面
的那些查询参数，按名字和按取值统计：`[ { "name": "utm_source", "value": "twitter", "count": 12 } ]`。

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../stats/pages?limit=5' \
  -H "authorization: Bearer $TOKEN"
```

```
[
  { "name": "/posts/hello", "value": 312, "url": "/posts/hello" },
  { "name": "/posts/world", "value": 254, "url": "/posts/world" }
]
```

`pages` 分解还会在 `url` 字段里给出 URL；`timeseries` 分解还会在 `date` 字段里给出这个桶的起点；
`query-parameters` 分解返回 `name`、`value` 和 `count`。其余分解只返回 `name` 和 `value`。
:::

::: endpoint GET /api/websites/:id/sessions
会话日志，最新的在最前面。

```
curl -s 'https://analytics.example.com/api/websites/3f2a1b4c-.../sessions?limit=2' \
  -H "authorization: Bearer $TOKEN"
```

```
[
  {
    "id": "9f8e7d6c-...",
    "websiteId": "3f2a1b4c-...",
    "createdAt": "2026-01-15T03:30:00",
    "updatedAt": "2026-01-15T03:42:10",
    "hostname": "blog.example.com",
    "channel": "search",
    "url": "/posts/hello",
    "title": "Hello",
    "referrer": "https://news.example.com/",
    "referrerPath": "/articles/one",
    "entryUrl": "/posts/hello",
    "browser": "Chrome",
    "os": "Linux",
    "device": "Desktop",
    "region": "DE",
    "subdivision": null,
    "city": null,
    "language": "en-GB",
    "screen": "1920x1080",
    "views": 3,
    "duration": 730
  }
]
```

一行会话记录存的是这个会话*最新*那一次浏览，是原地更新的；事件是只追加的。没有
IP 地址字段，因为根本不存 IP 地址。`channel` 是这次访问的来源（direct · search ·
social · email · ads），`referrerPath` 是来源页的路径 —— 两者只有来源页里有的时候才有。
:::

::: endpoint GET /api/websites/:id/events
自定义事件日志，最新的在最前面。

```
[
  {
    "id": "c1d2e3f4-...",
    "websiteId": "3f2a1b4c-...",
    "sessionId": "9f8e7d6c-...",
    "createdAt": "2026-01-15T03:35:00",
    "name": "signup",
    "url": "/pricing",
    "hostname": "blog.example.com",
    "data": "{\"plan\":\"free\"}"
  }
]
```

`data` 是你发过来的那个自由格式对象。存的时候一字不改，所以里面不能带个人数据。
:::

## 控制面

一个实例里所有*不是*分析的东西：日志、Search Console 导入、保存的报表、助手的
对话、团队，以及报表缓存。它们放在实例存储里 —— 一个自己的小数据库 —— 所以重建
分析数据的时候它们还在。

::: endpoint GET /api/logs
这个实例里发生过什么，最新的在最前面。

```
curl -H "authorization: Bearer $TOKEN" \
  'http://127.0.0.1:3000/api/logs?kind=import&limit=20'
```

```
[
  {
    "at": "2026-03-01T12:00:00",
    "level": "info",
    "kind": "import",
    "actor": null,
    "websiteId": "3f2a1b4c-...",
    "message": "imported 500 Search Console rows",
    "data": null
  }
]
```
:::

::: endpoint POST /api/gsc/import
导入一份 Search Console 导出。**要么全进要么全不进**：整个文件在同一个事务里
落地，所以一个中途失败的导出不留下半周的残行。

```
curl -X POST http://127.0.0.1:3000/api/gsc/import \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{
    "website": "3f2a1b4c-...",
    "source": "gsc.csv",
    "rows": [
      { "date": "2026-03-01", "query": "sumimi", "page": "https://example.com/",
        "clicks": 42, "impressions": 3100, "ctr": 0.0135, "position": 3.2 }
    ]
  }'
```

```
{ "id": 1, "rows": 1, "at": "2026-03-02T09:00:00" }
```

命令行做的是同一件事，而且自己读那个 CSV 文件：`sumimi gsc import gsc.csv --website <id>`。
:::

::: endpoint GET /api/websites/:id/gsc
导入进来的行，最新的一天排在前面。

```
[
  {
    "date": "2026-03-01",
    "query": "sumimi",
    "page": "https://example.com/",
    "clicks": 42,
    "impressions": 3100,
    "ctr": 0.0135,
    "position": 3.2
  }
]
```
:::

::: endpoint GET /api/websites/:id/gsc/imports
导入过什么，什么时候导的。

```
[{ "id": 1, "rows": 500, "at": "2026-03-02T09:00:00" }]
```
:::

::: endpoint POST /api/snapshots
给一份报表起个名字存下来。报表是*现在*跑的，问题跟答案都存下来 —— 所以存下来的
是一份保存的**问题**，不是一个保存的数字。

```
curl -X POST http://127.0.0.1:3000/api/snapshots \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{
    "name": "monday",
    "spec": { "website": "3f2a1b4c-...", "report": "summary",
              "startAt": 1772323200000, "endAt": 1772409600000 }
  }'
```

`report` 是十八种报表之一 —— `summary`、`timeseries`、`pages`、`referrers`、`browsers`、`os`、`devices`、`regions`、`subdivisions`、`cities`、
`languages`、`screens`、`channels`、`hosts`、`events`、`tags`、`queryParameters` 或 `sessions`。完整的那一份就是那些分解接口
接受的东西。
:::

::: endpoint POST /api/snapshots/:name/run
再跑一遍存好的报表：存下来的那个问题，对着*此刻*的数据问一遍，答案把旧的替掉。
:::

::: endpoint DELETE /api/snapshots/:name
忘掉一份存好的报表。有就是 `204`，没有就是 `404`。
:::

::: endpoint POST /api/chat/sessions
助手的对话。`GET` 把它们列出来，`POST` 开一个新对话；`GET /api/chat/sessions/:id` 返回它的消息，最早的在前，
`POST /api/chat/sessions/:id/messages` 加一条。
:::

::: endpoint POST /api/chat/sessions/:id/ask
问一个问题，拿一个答案。问题会变成一份报表 —— 跟面板要的是同一份报表 —— 报表跑
起来，答案从回来的那些数字里写出来。所以答案不会跟面板对不上，不会编出数字来，
也不需要 API key：什么都没有离开这台机器。

```
curl -X POST http://127.0.0.1:3000/api/chat/sessions/9f1c.../ask \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "question": "why did traffic drop last week?" }'
```

```
{
  "message": {
    "id": 12,
    "role": "assistant",
    "content": "Over the last 7 days: 1,204 page views. That is -12.4% against the previous 7 days. The biggest movers: /pricing (-180), /docs (-60).",
    "data": "{ ... the numbers the answer was made of ... }"
  },
  "facts": { "metric": "pageviews", "summary": { ... }, "movers": [ ... ] },
  "report": "summary"
}
```

它听得懂的问题，就是站主会问的那些：有多少访客或页面浏览，统计哪个窗口（`last 30 days`、
`this week`、`最近 30 天`），按页面、referrer、浏览器、设备还是地区拆开，再跟上一段比。中文的问
题就用中文回答。
:::

::: endpoint POST /api/websites/:id/ask
同一个助手，只是没有对话：一个问题，一个答案，什么都不记下来。MCP 服务器调的就
是它。

```
curl -X POST http://127.0.0.1:3000/api/websites/3f2a.../ask \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "question": "how many visitors in the last 30 days?" }'
```

```
{
  "text": "Over the last 30 days: 1,204 visitors.",
  "facts": { "metric": "visitors", "summary": { ... } },
  "report": "summary"
}
```

站点可以用 id 指，也可以用域名指。
:::

::: endpoint POST /api/teams
这个实例的团队。`GET` 把它们列出来，`POST` 建一个；`GET /api/teams/:id` 返回一个，`DELETE` 把它连同成员一
起删掉。

```
curl -X POST http://127.0.0.1:3000/api/teams \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "name": "Marketing" }'
```
:::

::: endpoint POST /api/teams/:id/members
一个团队的成员。`GET` 列出他们，`POST` 加一个或者改他的角色，`DELETE /api/teams/:id/members/:username` 删掉一个。角色是
`owner`、`member` 或 `viewer`。

**团队**角色写在成员关系上；账号自己保留它的**实例**角色。把一个账号放进团
队从来不会拿走它的实例权限，把它拿出来也不会给它加回去。

```
curl -X POST http://127.0.0.1:3000/api/teams/7a2e.../members \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "username": "alice", "role": "viewer" }'
```
:::

::: endpoint DELETE /api/cache
报表缓存。`GET` 说它存了多少条答案，`DELETE` 把它清空。

缓存带着它算出来时那版数据的版本号，以及算出来的那个时刻。只要版本还对得上，答
案就是准的。写过一次之后，答案在过期窗口允许的范围内仍然可以用 —— `SUMIMI_CACHE_STALE_SECS`，默认 30
秒，`0` 表示「只在数据没变的时候用」。这个窗口就是缓存值得有的原因：写入方每两
秒提交一次，只认当前版本的缓存在忙的站上永远不会命中。
:::

::: endpoint GET /api/uptime/targets
**目标** —— 这个实例盯着的那几台服务器。可用性是另一类东西：被盯着的是一个地
址，站点只是能被盯的东西之一。

`POST` 加一个。请求体里是 `url`（要去问的那个地址）与 `name`（读者认识它的名字）。`monitorType`
是探针的种类（`http`、`tcp`、`ping`），`intervalSecs`、`timeoutSecs`、`maxRetries` 与 `retryIntervalSecs` 是 Kuma 的那几个旋钮。
`orgId` 把目标放进你的某一个 org 里。

```
curl -X POST http://127.0.0.1:3000/api/uptime/targets \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{ "name": "My server", "url": "https://example.com/health" }'
```
:::

::: endpoint GET /api/uptime/targets/:id
一个目标。`PATCH` 改它，`DELETE` 不再看它。
:::

::: endpoint POST /api/uptime/targets/:id/check
**现在**检查这个目标，并把结果记下来。检查失败的时候还会问两个参照物（`bing.com` 和
`8.8.8.8:53`），所以「服务器挂了」和「这台机器没网」不会搞混。

```
curl -X POST http://127.0.0.1:3000/api/uptime/targets/9f1c.../check \
  -H "authorization: Bearer $TOKEN"'
```
:::

::: endpoint GET /api/uptime/events
**那些变化** —— 读者盯着的那张表。`limit` 说要多少条：默认 25，最多 500。
:::

## 静态文件

| 路径 | 给什么 |
| --- | --- |
| `GET /` | 面板的外壳 —— 一份很小的 HTML 文档，加载前端的 JavaScript。 |
| `GET /sumimi.js` | 采集器。 |
| `GET /app/{path}` | 面板的前端文件，来自 `SUMIMI_JS_DIR`。 |
| `GET /docs` | 这个文档站，来自 `SUMIMI_DOCS_DIR`。 |
| `GET /docs/{path}` | 文档站的各个页面。 |

## 一个完整的例子

登录、建一个站点、发一次上报、再把统计读回来 —— 一条龙：

```
# 1. 登录
TOKEN=$(curl -s -X POST http://127.0.0.1:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}' \
  | sed -n 's/.*"token":"\([^"]*\)".*/\1/p')

# 2. 建一个站点
SITE=$(curl -s -X POST http://127.0.0.1:3000/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}' \
  | sed -n 's/.*"id":"\([^"]*\)".*/\1/p')

# 3. 发一次页面浏览
curl -s -X POST http://127.0.0.1:3000/api/send \
  -H 'content-type: application/json' \
  -d "{\"type\":\"event\",\"website\":\"$SITE\",\"payload\":{\"url\":\"/hello\"}}"

# 4. 把数字读出来
sleep 3
curl -s "http://127.0.0.1:3000/api/websites/$SITE/stats" \
  -H "authorization: Bearer $TOKEN"
```

Sumimi 是一个独立的开源项目，是 Umami 的开源替代品，实现的是 Umami v2 的 HTTP
API。以 Apache-2.0 授权。

---

Sumimi 是一个独立的开源项目，是 Umami 的开源替代品，实现的是 Umami v2 的 HTTP API。
      以 Apache-2.0 授权。
