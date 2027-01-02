---
title: Documentation — Sumimi web analytics
description: The Sumimi documentation: install it, self-host it on a cheap VPS, put the tracker on a site, the HTTP API, the CLI, and the memory, privacy and FAQ references.
og_description: The Sumimi documentation: install it, self-host it on a cheap VPS, put the tracker on a site, the HTTP API, the CLI, and the memory, privacy and FAQ references.
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: Docs
date: 
lede: Everything there is to know about running Sumimi: how to put it on a box, how to put it
              on a site, what it promises and how much of your traffic it will take.
heading: Documentation
nav: Overview
article: docs-body
---

## Getting started

::: card-grid card-grid

::: card grid download | [Install](../install/)
Download the release archive, install the one executable, create the admin
account, start the server and put the tracker on a site.
:::

::: card grid card | [Self-host](../self-host/)
A complete deployment on a cheap VPS: systemd, a reverse proxy, TLS
certificates, the firewall, and backups you can actually restore from.
:::

## Using it

::: card-grid card-grid

::: card grid check | [Tracker](../tracker/)
Every way to put `sumimi.js` on a site: the script tag, TypeScript, self-hosting, a
CDN, several websites at once, and the web vitals.
:::

::: card grid database_alt | [HTTP API](../api/)
Every endpoint, with the request bodies, the response shapes, the
authentication rules and what each metric means.
:::

::: card grid window | [CLI](../cli/)
The offline analyser: read the database file directly or talk to a running
server. One binary, two modes — and an MCP server for agents.
:::

::: card grid pulse | [OpenTelemetry](../telemetry/)
The OTLP receivers: logs, metrics, traces and profiles, over HTTP or gRPC, in
JSON or protobuf — the addresses a collector already knows.
:::

## Reference

::: card-grid card-grid

::: card grid history | [Memory & capacity](../memory/)
The promise, where the memory goes, the four limits that keep it true, and the
table a deployment is sized from.
:::

::: card grid shield | [Privacy](../privacy/)
Exactly what is collected, what is refused, how the visitor identifier works,
and how to erase it.
:::

::: card grid search | [FAQ](../faq/)
The questions that come up most: how it differs from Umami, whether you need a
domain, and which binary to download.
:::

::: card grid lines | [The storage principles](../storage/)
Six principles about the shape of the data — what we believe, why it is true,
and the number that shows it. [中文](../zh/storage/).
:::

## And the rest

The [blog](../blog/) has the story behind all of this — why the storage engine changed, how
the numbers were measured, and the traps in measuring them. The [repository](https://github.com/sumimi-dev/sumimi) has the
design documents behind the pages: `AGENTS.md` is the architecture, `MEMORY.md` is the memory
strategy.
