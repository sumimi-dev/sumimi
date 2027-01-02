---
title: 文档
description: 运行 Sumimi 需要知道的一切：怎么把它装到一台机器上、怎么把它装到一个站点上、它承诺什么，以及它能吃下你多少流量。
og_description: 运行 Sumimi 需要知道的一切：怎么把它装到一台机器上、怎么把它装到一个站点上、它承诺什么，以及它能吃下你多少流量。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: 运行 Sumimi 需要知道的一切：怎么把它装到一台机器上、怎么把它装到一个站点上、
              它承诺什么，以及它能吃下你多少流量。
heading: 文档
nav: 概览
article: docs-body
---

## 上手

::: card-grid card-grid

::: card grid download | [安装](../install/)
下载发行包、装上那个可执行文件、建管理员账号、起服务，再把采集器放到站点上。
:::

::: card grid card | [自托管](../self-host/)
在便宜的 VPS 上完整部署：systemd、反向代理、TLS 证书、防火墙，以及真的能还原的
备份。
:::

## 使用

::: card-grid card-grid

::: card grid check | [采集器](../tracker/)
把 `sumimi.js` 放到站点上的每一种办法：script 标签、TypeScript、自托管、CDN、一次挂多
个站，以及 web vitals。
:::

::: card grid database_alt | [HTTP API](../api/)
每一个接口，连同请求体、响应形状、认证规则，以及每个指标是什么意思。
:::

::: card grid window | [命令行](../cli/)
那个离线分析器：直接读数据库文件，或者跟一个跑着的服务器说话。一个二进制，两种
用法 —— 还有给 agent 用的 MCP 服务器。
:::

::: card grid pulse | [OpenTelemetry](../telemetry/)
OTLP 接收端：日志、指标、链路与性能剖析，HTTP 或 gRPC，JSON 或 protobuf ——
collector 本来就认识的那些地址。
:::

## 参考

::: card-grid card-grid

::: card grid history | [内存与容量](../memory/)
那个承诺、内存花在哪里、让承诺成立的四道限制，以及部署时照着配的那张表。
:::

::: card grid shield | [隐私](../privacy/)
到底采了什么、拒绝了什么、访客标识是怎么工作的，以及怎么把它抹掉。
:::

::: card grid search | [常见问题](../faq/)
问得最多的那些：它和 Umami 有什么不同、你需不需要一个域名、该下哪个二进制。
:::

::: card grid lines | [存储那六条原理](../storage/)
关于数据形状的六条原理 —— 我们信什么、为什么是真的，以及哪个数证明它。
:::

## 还有别的

[博客](../blog/) 里是这一切背后的故事 —— 为什么换了存储引擎、那些数是怎么量的，以及量的时候
有哪些坑。[代码仓](https://github.com/sumimi-dev/sumimi) 里是这些页面背后的设计文档：`AGENTS.md` 是架构，`MEMORY.md` 是内存策略。
