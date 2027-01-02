---
title: Sumimi 数咪咪 —— 装进 5 美元机器里的网页分析
description: 比 Umami 少 57.5 倍的盘：同一批流量 12.96 GB 对 225.6 MB。面板一打开就是毫秒，182 MB 内存里每秒 2 万个事件。
og_description: 比 Umami 少 57.5 倍的盘 —— 同一批流量，12.96 GB 对 225.6 MB。面板一打开就是毫秒。256 MB 内存里每秒 2 万个事件。一个可执行文件、一个目录：不用装数据库服务，不要账号，不要账单，也不要任何把你数据带走的对外请求。
og_type: website
json_type: SoftwareApplication
json_name: Sumimi
section: 首页
date: 
nav: Sumimi 数咪咪 —— 装进 5 美元机器里的网页分析
article: none
---

把网站分析装进

5 美元一台

的机器

盘不再天天在长。面板一打开就是毫秒。

**比 Umami 少 57.5 倍的盘。****每秒 2 万个事件，182 MB 内存。**一个可执行
文件，一个目录：不用装数据库服务，不要账号，不要账单，也没有任何东西把你的数据
带走。

装它

看文档

[Postgres 的数据库只会长大 —— 同一块盘现在装得下七十二年的历史 →](blog/leaving-umami/)

一块 20 GB 的盘

少 57.5 倍

一个真实的 **Umami v2.20.2** 库 —— 八个站，7,344,377 个事件，三年半。
PostgreSQL：**12.96 GB**。同样的行在这里：**225.6 MB**。

## 你打开来看到的东西

每个网站是一屏：它的数、它这一段的曲线、还有流量是从哪儿来的。点一下，细节就浮
在上面 —— 指标、流量图、九张分解表、会话与事件。

## 三道天花板

盘、面板、机器 —— 什么分析工具都会撞上这三道墙。这里是每一道在这里要花多少。

盘

少 57.5 倍

**那个 Umami 库里 83% 是索引** —— 而那些表只往里追加，从不改。列式引擎压的是
重复。

面板

毫秒

三年历史的汇总面板：**Umami 的 PostgreSQL 要 996 ms，这里 87 ms**。

机器

2 万 / 秒

**整个进程**的峰值 —— 代码页、采集器、队列、引擎加起来，在 loopback 上量的。
每秒 4 万个事件时，它还是 182 MB。

## 这份流量占多少盘

一次浏览就几十个字节。装之前就能把盘算好。

| 你的流量 | 一年多少次浏览 | 一年占多少盘 | 十年 |
| --- | --- | --- | --- |
| **每天 100 次浏览** | 36 500 | **0.77 MB** | 7.7 MB |
| **每天 10 000 次浏览** | 3 650 000 | **77 MB** | 0.77 GB |

默认是**每次浏览 21 个字节**。**冷层**—— 把老的一天写成 Parquet 分片、放在
数据文件旁边——每小时封一天，报表把分片和热层的行当成一张表读。想全部留在一个
DuckDB 文件里就设 `SUMIMI_COLD_INTERVAL_SECS=0`，那时是每次浏览 50 个字节。

[读：字节住在哪 →](../storage/)

## 为什么是一个问题

盘和面板是同一个问题的两面：**只增不减的数据，天生不适合行式存储。**一个面板
读的是几百万行里的*一列*，其余的一概不看；而行式存储把整条记录放在一起，上面还
压着三十个索引。

列式引擎一列一列地存，让引擎把重复压掉，只读面板要的那一列。所以 **Sumimi**
是**编译进二进制里的 DuckDB**：没有一个数据库服务器要你装、要你守、要你升级
。

[读：为什么我离开了 Umami 和 Postgres →](blog/leaving-umami/)

## 你会得到什么

一个可执行文件，既是服务器，也是分析 CLI。

::: card-grid card-grid card-grid-2x2

::: card grid database | 一个目录的数据
所有东西都在一个目录的 `.duckdb` 文件里 —— 一个站一个文件。备份就是复制这个目录。
:::

::: card grid shield | 什么都不外传
没有遥测，没有崩溃上报，没有更新检查。不要 cookie，不要指纹，原始 IP 从来不存
。
:::

::: card grid list | Umami 的 API，一个字都不用改
Umami 官方面板和你已经在用的那段埋点代码，原样就能对着它跑。不用重写，也不用换
新的标签。
:::

::: card grid history | 离线的分析器
`sumimi` 这个 CLI 直接读同一个 DuckDB 文件 —— 在笔记本上查你的流量，不用跑服务器。
:::

有两件事值得知道：官方面板默认从 Umami 的 CDN 加载，把它指到你自己的那份（`SUMIMI_APP_URL=/app`
），你的浏览器就再也不会跟别人说话；还有日常那些事 —— 日志、升级、备份脚本 ——
都在 [自托管那篇](self-host/) 里。

## 装它

一条命令，一个卷。或者一个文件，如果你不想跑容器。

```
docker run -d --name sumimi \
  --restart unless-stopped \
  --memory 512m \
  -p 3000:3000 \
  -v sumimi-data:/data \
  ghcr.io/sumimi-dev/sumimi:latest
```

打开 `http://localhost:3000/`，用 **admin** 登录 —— 密码在日志里，只打一次。一个卷就是整个实例：
事件、账号、证书。备份就是把它复制走。

```
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
./sumimi serve --dir ./sumimi --port 3000
```

DuckDB 编进了那个可执行文件 —— 只复制一个文件，旁边什么都不用装。然后把埋点放
到你的站上：在面板里建一个网站，复制它的 id。

```
<script defer src="http://your-server:3000/sumimi.js" data-website-id="<website-id>"></script>
```

[读：完整的安装 →](install/)

## 你的 Umami 数据也跟着来

一条命令，出来的数字一模一样 —— 一项一项对得上。

```
sumimi migrate umami --pg postgres://user:pass@host:5432/umami
```

这些行落在冷层里，是一张**标准的 Iceberg 表** —— DuckDB、Spark、Polars 和
pandas 都能打开。搬完之后整个库小了 **57.5 倍**。

[读：把一个库搬过来 →](blog/after-the-migration/)

## 接下来去哪

::: card-grid card-grid

::: card grid download | [文档](docs/)
安装、在便宜 VPS 上自托管、把埋点放到站上、HTTP API、CLI，以及隐私承诺覆盖了什
么。
:::

::: card grid list | [博客](./blog/)
存储是怎么做的、代价是多少，一次一次测量 —— 方法和踩过的坑都写下来。
:::

::: card grid check | [GitHub](https://github.com/sumimi-dev/sumimi)
源码、issue 和设计文档 —— `AGENTS.md` 是架构，`MEMORY.md` 是内存策略。
:::

想换个存法也行：[四种存储后端，一个形状](blog/why-four-backends/) —— 默认是 DuckDB，也可以是 ClickHouse、PostgreSQL 或
SQLite。

Sumimi / 数咪咪 是一个独立的开源项目，是 Umami 的开源替代品，实现了 Umami v2
的 HTTP API，没有使用 Umami 的任何素材。以 Apache-2.0 授权。第三方名字仅作指代
。

---

Sumimi / 数咪咪 是一个独立的开源项目，是 Umami 的开源替代品，实现了 Umami v2 的 HTTP API，
      没有使用 Umami 的任何素材。以 Apache-2.0 授权。第三方名字仅作指代。
