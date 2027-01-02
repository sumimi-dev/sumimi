---
title: OpenTelemetry 接收端
description: 四个 OpenTelemetry 信号走 OTLP：collector 已经认识的地址，JSON 或 protobuf，HTTP 或 gRPC —— 日志、指标、链路与性能剖析。
og_description: 四个 OpenTelemetry 信号走 OTLP：collector 已经认识的地址，JSON 或 protobuf，HTTP 或 gRPC —— 日志、指标、链路与性能剖析。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: Sumimi 用 OTLP 收 OpenTelemetry 的信号 —— collector 本来就认识的地址，JSON 或 protobuf，
              HTTP 或 gRPC。collector、agent，或者任何一个说 OTLP 的客户端，都可以把日志、指标、链路与
              性能剖析发过来，不必知道 Sumimi 是什么：路径是标准自己的路径，落下来的行则进 Sumimi 自己的表 —— `otel_log`、`otel_metric`、`otel_span` 和 `otel_profile`。
heading: OpenTelemetry
nav: OpenTelemetry
article: docs-body
---

## 四个接收端

| 信号 | 路径 | 说明 |
| --- | --- | --- |
| 日志 | `POST /v1/logs` | 标准自己的路径。 |
| 指标 | `POST /v1/metrics` | 标准自己的路径。 |
| 链路 | `POST /v1/traces` | 标准自己的路径。 |
| 性能剖析 | `POST /v1development/profiles` | 标准的*开发中*路径 —— profiles 这个信号还是 [Alpha](https://opentelemetry.io/docs/specs/otel/document-status/)，所以标准给了它一个带版本的路径。 |

一个请求发过去，行就落下来了。下面是一个 span，用标准自己的 JSON 写的：

```
curl -s -X POST http://127.0.0.1:3000/v1/traces \
  -H "Authorization: Bearer $TOKEN" \
  -H "Content-Type: application/json" \
  -d '{
    "resourceSpans": [{
      "resource": {
        "attributes": [{ "key": "service.name", "value": { "stringValue": "web-frontend" } }]
      },
      "scopeSpans": [{
        "scope": { "name": "web-frontend" },
        "spans": [{
          "traceId": "fa3b5591d0252abdef78bc70702690c5",
          "spanId": "f77258ecb4691836",
          "name": "GET /products",
          "kind": 2,
          "startTimeUnixNano": "1793998201537338128",
          "endTimeUnixNano": "1793998201612168922",
          "attributes": [{ "key": "http.method", "value": { "stringValue": "GET" } }],
          "status": { "code": 1 }
        }]
      }]
    }]
  }'
```

每个接收端都按调用方要的那种编码来收：`content-type` 说它是哪一种。`application/x-protobuf` 是 collector 的默
认，`application/json` 是同一条消息的标准 JSON 编码，gzip 的请求体会先解开再读。

接收端与 API 的其余部分用同一套凭据 —— 一个 bearer token，会话或 API key 都行
—— 遥测数据落在这个调用方所属的 org 里。

## gRPC 的服务名

标准也定义了 gRPC，消息体还是那个 protobuf，前面多一层 gRPC 的帧：

| 信号 | 服务 |
| --- | --- |
| 日志 | `/opentelemetry.proto.collector.logs.v1.LogsService/Export` |
| 指标 | `/opentelemetry.proto.collector.metrics.v1.MetricsService/Export` |
| 链路 | `/opentelemetry.proto.collector.trace.v1.TraceService/Export` |
| 性能剖析 | `/opentelemetry.proto.collector.profiles.v1development.ProfilesService/Export` |

导出的回答是标准自己的：一个空对象，里面一个 `partialSuccess`，表示什么都没被丢下，编码与请
求一样。gRPC 的调用把同样的话放在 trailers 里。

## 留了什么

每个信号有自己的一张表 —— `otel_log`、`otel_metric`、`otel_span` 和 `otel_profile` —— 而这些行所指向的 resource 自
己也占一行，用它的属性的哈希来认。名字都是 OpenTelemetry 自己的：时间戳是纳秒
，severity 是 OTel 的数字，span 的 trace id 与 span id 是十六进制。

属性放进三张 map —— 文本的、数字的和日期的 —— 键就是它带来的那个带点的名字，所
以 `service.name` 就是 `service.name`，不是单独一列。约定俗成的那几个会被提出来：查询筛的是 `service_name`，不
是一张 map。

记录里笨重的部分整体留着，就是它们进来的那份 JSON：span 的 events 与 links、指
标点的 exemplars、性能剖析的 samples —— 剖析自己的那几张表也放在旁边，因为
sample 是按索引指着它们的。

## 读回来

遥测数据是从面板自己的接口读回来的，窗口与筛法都跟 API 的其余部分一样：

| 接口 | 回答什么 |
| --- | --- |
| `GET /api/otel/logs` | 日志记录的一页，最新的在前。 |
| `GET /api/otel/metrics` | 指标点，最新的在前。 |
| `GET /api/otel/spans` | 一条链路的 spans，最早的在前。 |
| `GET /api/otel/profiles` | 性能剖析的一页，最新的在前。 |
| `GET /api/otel/overview` | 按 resource、按时间桶、按 severity 的计数。 |
| `GET /api/otel/series` | 一个指标的序列。 |
| `GET /api/otel/metric-names` | 一个窗口里的指标名。 |
| `GET /api/otel/resources` | 这些遥测说的是谁。 |
| `GET /api/otel/extent` | 遥测在哪儿 —— 最早与最晚的那一刻。 |

四个引擎 —— DuckDB、SQLite、PostgreSQL 与 ClickHouse —— 留着同样的表，给出同样
的数；语句只写一遍，各引擎用自己的方言跑它。

接收端属于 Apache-2.0 授权的 Sumimi 的一部分。OpenTelemetry 的名字、路径与载荷
都是 OpenTelemetry 项目自己的。

---

接收端属于 Apache-2.0 授权的 Sumimi 的一部分。OpenTelemetry 的名字、路径与载荷都是
      OpenTelemetry 项目自己的。
