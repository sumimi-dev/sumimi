---
title: The OpenTelemetry receivers — point a collector at this instance
description: The four OpenTelemetry signals over OTLP: the addresses a collector already knows, in JSON or protobuf, over HTTP or gRPC — logs, metrics, traces and profiles.
og_description: The four OpenTelemetry signals over OTLP: the addresses a collector already knows, in JSON or protobuf, over HTTP or gRPC — logs, metrics, traces and profiles.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: Sumimi takes the OpenTelemetry signals over OTLP — the addresses a collector already knows,
              in JSON or in protobuf, over HTTP or over gRPC. A collector, an agent, or any OTLP client
              can send its logs, its metrics, its traces and its profiles without knowing anything about
              Sumimi: the paths are the standard's own; the rows land in Sumimi's own tables — `otel_log`, `otel_metric`, `otel_span` and `otel_profile`.
heading: OpenTelemetry
nav: OpenTelemetry
article: docs-body
---

## The four receivers

| Signal | Path | Note |
| --- | --- | --- |
| Logs | `POST /v1/logs` | The standard's path. |
| Metrics | `POST /v1/metrics` | The standard's path. |
| Traces | `POST /v1/traces` | The standard's path. |
| Profiles | `POST /v1development/profiles` | The standard's *development* path — the profiles signal is still [Alpha](https://opentelemetry.io/docs/specs/otel/document-status/), so the standard gives it a versioned path of its own. |

One request, and the rows are there. This is a span, in the standard's own
JSON:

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

Every receiver takes the payload in the encoding the caller asks for: the `content-type`
says which. `application/x-protobuf` is the collector's default, `application/json` is the standard's JSON
encoding of the same message, and a gzipped body is unpacked before it is
read.

The receivers are behind the same credentials as the rest of the API — a
bearer token, a session or an API key — and the telemetry lands in the org of
that caller.

## The gRPC services

The standard defines gRPC as well, and the body is the same protobuf with
gRPC's frame in front of it:

| Signal | Service |
| --- | --- |
| Logs | `/opentelemetry.proto.collector.logs.v1.LogsService/Export` |
| Metrics | `/opentelemetry.proto.collector.metrics.v1.MetricsService/Export` |
| Traces | `/opentelemetry.proto.collector.trace.v1.TraceService/Export` |
| Profiles | `/opentelemetry.proto.collector.profiles.v1development.ProfilesService/Export` |

The answer to an export is the standard's own: an empty object with a `partialSuccess` that
says nothing was dropped, in the encoding the request came in. A gRPC call
says the same thing in its trailers.

## What is kept

Each signal has a table of its own — `otel_log`, `otel_metric`, `otel_span` and `otel_profile` — and the resource
the rows are about is a row of its own, identified by the hash of its
attributes. The names are OpenTelemetry's own: the timestamps are nanoseconds,
the severities are OTel's numbers, the spans keep their trace and span ids in
hex.

The attributes go into three maps — a text map, a number map and a date map —
under the dotted name they came with, so `service.name` is `service.name` and not a column of its
own. The well-known ones are lifted out: a query filters on `service_name` and not on a
map.

The bulky parts of a record stay whole, as the JSON they came in: the events
and the links of a span, the exemplars of a metric point, and the samples of a
profile — with the profile's own tables beside them, because a sample points
into them by index.

## The reads

The telemetry is read back through the dashboard's own endpoints, with the
same window and the same filters as the rest of the API:

| Endpoint | What it answers |
| --- | --- |
| `GET /api/otel/logs` | The page of log records, the newest first. |
| `GET /api/otel/metrics` | The metric points, the newest first. |
| `GET /api/otel/spans` | The spans of one trace, the earliest first. |
| `GET /api/otel/profiles` | The page of profiles, the newest first. |
| `GET /api/otel/overview` | The counts per resource, per bucket and per severity. |
| `GET /api/otel/series` | The series of one metric. |
| `GET /api/otel/metric-names` | The names of the metrics of a window. |
| `GET /api/otel/resources` | What the telemetry is about. |
| `GET /api/otel/extent` | Where the telemetry is — the first moment and the last. |

The four engines — DuckDB, SQLite, PostgreSQL and ClickHouse — keep the same
tables and answer the same numbers; the statements are written once and each
engine runs them in its own dialect.

The receivers are part of the Apache-2.0 licensed Sumimi. The OpenTelemetry
names, the paths and the payloads are the OpenTelemetry project's own.

---

The receivers are part of the Apache-2.0 licensed Sumimi. The OpenTelemetry names, the paths
      and the payloads are the OpenTelemetry project's own.
