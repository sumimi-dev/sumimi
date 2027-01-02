---
title: 命令行 —— 离线分析数据
description: sumimi 命令行：直接读数据库文件，或者跟一个跑着的服务器说话；导出报表、备份、裁剪数据，还能跑 MCP 服务器。
og_description: 那个离线分析器：直接读数据库文件，或者跟一个跑着的服务器说话。一个二进制，两种用法，还有给 agent 用的 MCP 服务器。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: `sumimi` 是一个自带 DuckDB 的独立可执行文件 —— 不用再装什么共享库。
              同一个程序既是服务器（`sumimi serve …`）也是分析器
              （`sumimi summary …`）；这一页讲的是分析器那一半。
              它读的是 `.duckdb` 文件还是隔着 HTTP 跟一个跑着的服务器说话，
              回答的都是同样的问题 —— 所以同一条命令，把文件拷到笔记本上能用，在那台机器本机上也能用。
heading: `sumimi` 命令行
nav: 命令行
article: docs-body
---

## 一个二进制，两种模式

只有一个文件要下载。发行包里还带了两个 **符号链接**：`sumimi-server` 和 `sumimi-client`，都指向 `sumimi`
，给喜欢写明名字的人用；程序按自己被调用的那个名字来切模式。所以 `sumimi-server serve` 和 `sumimi-client summary` 都
能跑，但它们是同一个可执行文件。

| 我想…… | 命令 |
| --- | --- |
| 跑服务器 | `sumimi serve --db ./sumimi/data.duckdb --port 3000` |
| 管理管理员账号 | `sumimi admin --username admin` |
| 打印解析后的配置 | `sumimi config` |
| 分析一个数据库 | `sumimi summary <website-id> --from 7d` |
| 把流量拆开看 | `sumimi pages`、`sumimi referrers`、`sumimi browsers`、`sumimi os`、`sumimi devices`、`sumimi regions`、`sumimi subdivisions`、`sumimi cities`、`sumimi languages`、`sumimi screens`、`sumimi channels`、`sumimi hosts`、`sumimi tags`、`sumimi query-parameters` |
| 看原始记录 | `sumimi events`、`sumimi sessions`、`sumimi timeseries` |
| 导出一份报表 | `sumimi export <website-id> pages --format csv` |
| 给数据库灌一批演示流量 | `sumimi seed --db ./sumimi/data.duckdb` |
| 执行保留期 / 删掉一个站 | `sumimi prune`、`sumimi erase` |
| 把死空间还回来 | `sumimi compact` |
| 导入 Search Console 的行 | `sumimi gsc import gsc.csv --website <id>`、`sumimi gsc list --website <id>` |
| 存下某个服务器的凭据 | `sumimi login <url>` |
| 把别的系统的数据搬进来 | `sumimi migrate umami --pg postgresql://…`、`sumimi migrate plausible --clickhouse http://… --pg postgresql://…` |
| 把一份 Parquet 语料装进来 | `sumimi import --dir <directory>` |

`serve`、`admin` 和 `config` 这三个子命令属于服务器那一半，在 [安装指南](../install/) 和 [自托管指南](../self-host/) 里讲。这一页剩下的
全是分析器。

## 两种来源，一套接口

来源只能选一个。多数子命令在两种模式下都能用。

| 模式 | 参数 | 说明 |
| --- | --- | --- |
| 本地文件 | `--db <path>`（默认 `<dir>/data.duckdb`） | 文件以只读方式打开。`prune`、`erase`、`compact` 和 `seed` 会以读写方式打开。 |
| HTTP API | `--url http://host:3000`，再加 `--username`/`--password` 或 `--token` | 用 `POST /api/login` 以管理员账号登录，把 token 缓存在 `~/.config/sumimi/credentials.json`（权限 `0600`）。 |

有六个子命令只能本地跑，因为它们动的是数据库文件本身，不是文件里的数据：`seed`（
写入演示流量）、`prune`（执行保留窗口）、`erase`（删掉一个站点）、`compact`（把文件复制一份
再换上去）、`migrate`（读另一个系统的数据库，把那些行写进本实例的冷层）和 `import`（把一
份语料装进本实例的冷层 —— 一个目录，每个站点一个子目录）。

```
# 读一个数据库文件
sumimi summary --db /var/lib/sumimi/sumimi.duckdb 3f2a...

# 或者跟一个跑着的服务器说话
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a...

# 用你手上已经有的 token
sumimi summary --url http://127.0.0.1:3000 --token eyJhbGciOi... 3f2a...
```

HTTP 模式下，命令向服务器要数字；本地模式下，它直接对着文件跑*同一段*查询。这
两者不是互相的近似值 —— 是同一段查询代码，所以数字是一致出来的，不是约定出来的
。

## 常用参数

| 参数 | 含义 |
| --- | --- |
| `--db <path>` | 要读的数据库文件（本地模式）。默认 `<dir>/data.duckdb` —— `--dir` 取默认值时就是 `sumimi/data.duckdb`。事件放在 `<path>.sites/` 里，一个站一个文件，就在它旁边。 |
| `--dir <path>` | 实例目录：账号、日志、导入和缓存都在里面。默认 `sumimi`。 |
| `--backend <name>` | 数据引擎：`duckdb`（默认）、`sqlite`、`postgres` 或 `clickhouse`。四者存同样的表、答同样的报表。选 `postgres` 和 `clickhouse` 时数据库不是文件，地址由 `SUMIMI_POSTGRES_URL` 和 `SUMIMI_CLICKHOUSE_URL` 给出。 |
| `--url <url>` | 跑着的服务器的根 URL（HTTP 模式）。 |
| `--token <token>` | HTTP 模式用的 bearer token。绕过凭据缓存。 |
| `--username <name>` | HTTP 模式用的管理员用户名。 |
| `--password <pass>` | HTTP 模式用的管理员密码。 |
| `--json` | 输出机器可读的结果，而不是表格。 |
| `--from <date>` | 窗口起点。可以是相对区间（`7d`、`24h`、`30m`）、日期（`2026-01-01`）、时间戳（`2026-01-01T10:00:00`）或者 RFC 3339 时间戳（`2026-01-01T10:00:00Z`）。 |
| `--to <date>` | 窗口终点。格式跟 `--from` 一样。 |
| `--limit <n>` | 按行出的报表最多显示多少行。默认 50。 |

站点 id 是位置参数，不是选项：`sumimi pages 3f2a...`。`--from`、`--to` 和 `--limit` 跟在它后面。`summary` 收站点 id
和窗口，但收不了 `--limit`；`websites` 一个参数都不收。

跟来源有关的那些选项都有对应的环境变量：`SUMIMI_DB`、`SUMIMI_URL`、`SUMIMI_TOKEN`、`SUMIMI_ADMIN_USER`、`SUMIMI_ADMIN_PASSWORD`、`SUMIMI_DIR` 和 `SUMIMI_BACKEND`。

## 命令

### `websites`

列出这个实例的那些站点 —— 从数据库文件读，或者问一个跑着的服务器。

```
sumimi websites --db /var/lib/sumimi/sumimi.duckdb
sumimi websites --url http://127.0.0.1:3000 --username admin --password '...'
```

```
ID                                    NAME          DOMAIN       CREATED
------------------------------------  ------------  -----------  --------------------------
3f2a1b4c-5d6e-7f80-9a1b-2c3d4e5f6071  My Blog       blog.example.com  2026-01-12
7c8d9e0f-1a2b-3c4d-5e6f-708192a3b4c5  My Shop       shop.example.com  2026-02-03
```

### `summary`

一个窗口里的那几个头条数字：页面浏览、访客、访问、跳出和平均访问时长。

```
sumimi summary --db ./sumimi/data.duckdb 3f2a... --from 7d
```

```
METRIC              VALUE
------------------  -----
Pageviews           1523
Visitors            842
Views                611
Bounces              233
Visit duration (s)    84
```

### `pages`

访问最多的路径。

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --limit 5
```

```
NAME                                VALUE
----------------------------------  -----
/posts/hello                          312
/posts/world                          254
/pricing                               98
```

### `referrers`

流量是从哪儿来的。

```
sumimi referrers --db ./sumimi/data.duckdb 3f2a...
```

```
NAME                             VALUE
-------------------------------  -----
(direct)                         223
https://www.google.com/          213
https://duckduckgo.com/          104
```

没有 referrer 的访问算成 `(direct)`，不是 `unknown`。

### `browsers`

浏览器分解。操作系统、设备、地区、语言和屏幕分解各有自己的子命令：`os`、`devices`、
`regions`、`languages` 和 `screens`。它们收一样的参数，打印一样的表格形状。

```
sumimi browsers  --db ./sumimi/data.duckdb 3f2a...
sumimi os       --db ./sumimi/data.duckdb 3f2a...
sumimi devices  --db ./sumimi/data.duckdb 3f2a...
sumimi regions --db ./sumimi/data.duckdb 3f2a...
```

### `events`

自定义事件，按名字分组计数 —— 跟 `/stats/events` 接口返回的分解一样。

```
sumimi events --db ./sumimi/data.duckdb 3f2a...
```

```
NAME                  VALUE
--------------------  -----
newsletter_subscribe  34
signup                23
download              8
```

要看单条事件记录 —— 连同它们的属性 —— 用 API 的 `/api/websites/:id/events` 接口，它返回原始日志而不是
分解。

### `sessions`

会话日志，最新的在最前面。

```
sumimi sessions --db ./sumimi/data.duckdb 3f2a... --limit 3
```

### `timeseries`

页面浏览随时间的变化，按窗口给按小时或按天。

```
sumimi timeseries --db ./sumimi/data.duckdb 3f2a... --from 30d
```

```
DATE                  VIEWS
--------------------  -----
2026-10-25T00:00:00Z    31
2026-10-26T00:00:00Z    68
2026-10-27T00:00:00Z   102
```

### `export`

把一个站的数据导出成 JSON 或 CSV。

```
sumimi export --db ./sumimi/data.duckdb 3f2a... pages --format csv > traffic.csv
sumimi export --db ./sumimi/data.duckdb 3f2a... summary --format json > traffic.json
```

报表名跟在站点 id 后面，指明要导出什么：`summary`、`pages`、`referrers`、`browsers`、`events`、`sessions` 或 `timeseries`。
格式是 `json`（默认）或 `csv`。

导出很大的窗口时，把输出写进文件而不是打在终端上；表格形状是给人读的，导出格式
是给别的程序吃的。

> 自定义事件属性
>
> 自定义事件的属性是自由格式的数据，是你埋点的时候给的。CLI 会原样打印它们，导出
> 也会把它们写进文件。如果里面有个人数据，那就是你数据库里的个人数据 —— 看看[隐
> 私那页](../privacy/)。

### `seed`

给数据库灌一批**合成的**演示流量，这样你不用把真站指过去也能看看面板 —— 或者
看看它的演示。数据全是编出来的：编的域名、编的访客、编的流量形状。

```
sumimi seed --db ./sumimi/data.duckdb --days 30 --visitors 140 \
  --website "Example Blog" --domain example.com
```

```
seeded 3992 page views and 724 events
seed: 11935966404845305857
as of: 2026-01-15T00:00:00
website: e00f7a9b-ab5c-46ac-8293-f28541b85172
start the server and open the dashboard to see it
```

| 参数 | 默认 | 含义 |
| --- | --- | --- |
| `--db <path>` | `<dir>/data.duckdb` | 要写进去的数据库文件。不存在就建一个。 |
| `--days <n>` | `30` | 生成多少天的历史。 |
| `--visitors <n>` | `120` | 大概每天多少访客。 |
| `--website <name>` | `Example Blog` | 要灌数据的那个站的名字。没有就建一个。 |
| `--domain <domain>` | `example.com` | 被灌数据的那个站的域名。 |
| `--seed <n>` | `11935966404845305857` | 生成器的种子。同样的种子加同样的 as-of，给出同样的行。 |
| `--as-of <moment>` | 运行 seed 的那一刻 | 生成的历史截至什么时候：`YYYY-MM-DD`（UTC 零点）或一个 RFC 3339 时间。钉住它，同样的种子每次给出同样的行。 |
| `--replace` | 关 | 新行写进去之前，要不要先把这个站原来的行删掉。 |

生成出来的流量不是均匀的噪声：页面、referrer、地区和浏览器都按加权分布走，有些
访客同一天里会回来看几次，周末比工作日低，中间还记下了一些自定义事件。

> 先把服务器停掉
>
> `seed` 是直接往数据库文件里写的，而 DuckDB 一个文件只允许一个写者。灌数据之前
> 先把服务器停掉，灌完再起来。

### `geoip download`

下载**地理位置数据库**，这样服务器才能算出访客在哪儿：地区、一级行政区、城市
和坐标。

```
sumimi geoip download
```

```
[sumimi] wrote ./sumimi/geoip/DBIP-Lite.mmdb (60.2 MB)
[sumimi] the download was 12.4 MB
[sumimi] the server holds the file in memory: about 60.2 MB
[sumimi] the geolocation is ready — restart the server to use it
[sumimi] Geolocation data by DB-IP (https://db-ip.com), under the Creative Commons BY 4.0 licence.
```

| 参数 | 默认 | 含义 |
| --- | --- | --- |
| `--region` | off | 小的那个数据库：只有地区。落成 `DBIP-Lite-Country.mmdb`，体积大约是十分之一 —— 小机器能整个放进内存里的就是它。 |
| `--dir <path>` | `sumimi` | 实例目录。数据库落在 `<path>/geoip/`。 |

这个数据库是 **DB-IP Lite**，**mmdb 格式** —— 跟 MaxMind 用的是同一个格式
。它不随 Sumimi 一起发：它有几十兆，而且每个月都会过时，所以下载这件事是站主自
己的活儿。

城市库（`DBIP-Lite.mmdb`）大约 **60 MB**，地区库（`DBIP-Lite-Country.mmdb`）大约 **4 MB**。命令会打出写进去
的体积和下载的体积：下载的是压缩过的，落在盘上的不是。

服务器启动的时候从实例目录里读它。**没有它，什么都查不到** —— 地区就还是从边
缘请求头（`CF-IPCountry` 之类）里来，跟以前一样。下载完重启服务器。

> 署名不是可选项
>
> DB-IP Lite 走的是 Creative Commons BY 4.0 授权：可以免费用，前提是署上 DB-IP。
> 命令会把这行署名打出来；你在哪儿展示报表，就把它留在哪儿。

### `prune`

执行保留窗口：删掉比配置的天数更老的会话和事件。`0` 天就是全都留着，什么都不删
。

```
# 本地文件 —— 只有这条命令会以读写方式打开它
sumimi prune --db /var/lib/sumimi/sumimi.duckdb 3f2a...
```

这个命令只能本地跑：服务器还没有裁剪接口，所以 `prune` 只能作用于数据库文件，别处
不行。把服务停掉，裁完文件，再把服务起回来 —— 永远不要让 CLI 去动一个服务器正
打开着的数据库文件。

### `erase`

删掉一个站点和它全部的数据。这就是那个「被遗忘权」按钮：`erase` 会把站点、它的会话
和它的事件一起删掉。

```
sumimi erase --db /var/lib/sumimi/sumimi.duckdb 3f2a...
```

除非给了 `--yes`，否则它会问一次确认。跟 `prune` 一样，这个只能本地跑。服务器开着的时
候要删一个站点，就去调 `DELETE /api/websites/:id`。

### `compact`

把死空间还回来。它是复制一份再换上去：那些表被写进一个新文件，复制完成之后新文
件替掉老文件。DuckDB 从不把删掉或改掉的那部分块还回来，所以一个写过又改过的文
件就一直带着它们。

```
# 实例的每一个文件
sumimi compact --db /var/lib/sumimi/sumimi.duckdb

# 只做某一个站的文件
sumimi compact --db /var/lib/sumimi/sumimi.duckdb 3f2a...

# 就算没什么可省的也照做
sumimi compact --db /var/lib/sumimi/sumimi.duckdb --force
```

死空间不到一兆字节，而且不到文件的二十分之一，就不值得复制 —— 因为复制要把整个
文件读一遍再写一遍。`--force` 会不管这些照做。命令会打出复制前后的大小，以及还回来多
少。

跟 `prune` 和 `erase` 一样，这一条只能本地跑，而且它**只支持 DuckDB**：换别的后端会
直接报错，因为死空间是 DuckDB 才有的。跑的时候服务器必须停着 —— 在打开的文件句
柄下改名，会让服务器继续读老文件。

### `gsc import`、`gsc list`

Search Console 的导入：`sumimi gsc import` 读一份 Search Console 的导出，把那些行写进一个站；
`sumimi gsc list` 列出已经导入的东西。导出是一个 CSV 文件，站是必填的 —— `--website` 拿站号。

```
sumimi gsc import gsc.csv --website 3f2a...
sumimi gsc list --website 3f2a...
```

`gsc list` 默认显示 20 行；`--limit` 能改。

### `migrate umami`，`migrate plausible`

把另一个系统的数据搬进这个实例。行落在**冷层**里，是标准的 Iceberg 表 —— 报
表读得到，任何 Iceberg 读法也读得到。什么都不下载、什么都不装：产品自己的引擎
直接去问源数据库。

```
# Umami 的 PostgreSQL
sumimi migrate umami --pg postgresql://user:password@host/dbname

# Plausible 的 ClickHouse（站点在它的 PostgreSQL 里）
sumimi migrate plausible --clickhouse http://host:8123 \
  --pg postgresql://user:password@host/dbname
```

| 参数 | 默认 | 含义 |
| --- | --- | --- |
| `--pg <url>` | **必填** | PostgreSQL 的 URL，要能从这台机器连上。`migrate plausible` 时站点也在里面。 |
| `--clickhouse <url>` | `http://localhost:8123` | ClickHouse 的 HTTP 接口。只有 `migrate plausible` 用。 |
| `--database <name>` | `plausible_events` | 事件所在的库。只有 `migrate plausible` 用。 |
| `--user <name>` | 无 | ClickHouse 的用户。只有 `migrate plausible` 用。 |
| `--password <pass>` | 无 | ClickHouse 的密码。只有 `migrate plausible` 用。 |

这一条只能本地跑：它写进实例自己的 DuckDB 文件，所以 `--url` 对它不适用。

### `import`

把一份语料装进本实例 —— 一个目录，每个站点一个子目录，里面是 Parquet 文件。那
些行落在**冷层**里，还是标准的 Iceberg 表（跟 `migrate` 放的地方一样），所以报表读
得到，别的 Iceberg 读取器也读得到。不用编译，也不用下载：语料就是数据，这个命
令就是安装器。

```
sumimi import --dir ~/corpus/v1 --instance ./sumimi
```

| 参数 | 默认 | 意思 |
| --- | --- | --- |
| `--dir <目录>` | **必填** | 语料：每个站点一个子目录，里面是 `website_event.parquet`，旁边放着 `manifest.json`。子目录的名字就是站点的 id。 |
| `--instance <目录>` | `sumimi` | 行装进哪个实例 —— 服务器读的那个。 |

要是文件里的行带着别的站点的 id，导入这一步就拒绝了 —— 不会等到报表里才发现。

### `channels`、`subdivisions`、`cities`、`hosts`、`tags`

其余的分解：流量渠道（direct、Search、Social、email、paidAds、referral、
affiliate、sms、llm、Shopping、Video）、访客的一级行政区和城市、站点的主机名，
还有自定义事件的标签。它们的参数跟别的报表一样。

```
sumimi channels --db ./sumimi/data.duckdb 3f2a...
sumimi subdivisions  --db ./sumimi/data.duckdb 3f2a...
sumimi cities   --db ./sumimi/data.duckdb 3f2a...
sumimi hosts    --db ./sumimi/data.duckdb 3f2a...
sumimi tags     --db ./sumimi/data.duckdb 3f2a...
```

`sumimi query-parameters` 给出被访问页面的查询参数，按名字和按取值统计。

```
sumimi query-parameters --db ./sumimi/data.duckdb 3f2a...
```

### `uptime`

查一个站是不是活着。站没应答的时候，还会去问两个参照物 —— `bing.com` 和 `8.8.8.8:53` —— 这样「
站挂了」和「这台机器没网」就不会搞混。

```
# 它活着吗？
sumimi uptime https://example.com

# 多盯着一个站的几个接口
sumimi uptime --website 3f2a... --add https://example.com/health
sumimi uptime --website 3f2a... --list
sumimi uptime --website 3f2a... --remove https://example.com/health

# 现在就把一个站的所有接口都查一遍
sumimi uptime --website 3f2a... --check-all
```

检查结果记在实例存储里（用了 `--url` 就发给 API）。一次失败的检查会说明是不是网络
的问题。

### `service`

把服务器当服务跑 —— **不用 systemd，不用 root，不用 init 脚本**。服务器跑在
一个监管进程下面：那是第二个进程，它管着服务器，服务器挂了它就把它重启。所有东
西都在实例目录里面，所以这个服务是以安装它的那个用户的身份跑的。

```
# 启动，带一个域名：证书就是为它签的
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com

# 它现在在干什么？
sumimi service status --dir ~/sumimi

# 停掉 —— 写缓冲会落盘，实例存储会做检查点
sumimi service stop --dir ~/sumimi

# 停掉再起来，参数不变
sumimi service restart --dir ~/sumimi
```

`start` 的那些参数就是服务器自己的：`--domain`、`--email`、`--port`、`--host` 和 `--ssl-port`，加上全局的 `--dir`、`--db`
和 `--backend`。服务器的输出写进 `<dir>/service/log`。

```
$ sumimi service status --dir ~/sumimi
state:     running
pid:       41553 (supervisor)
server:    41572
uptime:    3602s
restarts:  0
port:      3000
dashboard: https://stats.example.com/
instance:  /home/you/sumimi
log:       /home/you/sumimi/service/log
```

要是服务器老是挂，监管进程会在 `restarts` 里说出来，连着五次失败之后就放弃，而不是一
直去重启一个已经坏掉的东西。整套部署在 [自托管指南](../self-host/) 里。

### `ping`

问一个服务器要它的心跳。退出码就是答案：应答了是零，没应答是一。这是容器健康检
查用的。

```
$ sumimi ping --url http://127.0.0.1:3000
http://127.0.0.1:3000 is up (version 0.25.0)
```

## MCP 服务器

`sumimi mcp` 说的是 [Model Context Protocol](https://modelcontextprotocol.io)：JSON-RPC 2.0 跑在 stdio 上，就是 MCP 客户端期待的样子。它把分
析能力做成**三个工具** —— 要数字、要答案、还有记一个事件：

| 工具 | 做什么 |
| --- | --- |
| `sumimi_report` | 跑一份报表 —— 汇总、最多的页面、流量来源、各个分解、会话、时间序列 —— 然后把数字以 JSON 给你。 |
| `sumimi_record` | 记一次页面浏览或者一个自定义事件，走的是采集器发数据的那个接口。 |
| `sumimi_ask` | 用大白话问一个问题，答案从数据库里算出来。 |

```
# 对着一个跑着的服务器
sumimi mcp --url http://127.0.0.1:3000 --token '...'

# 对着一个本地数据库（服务器占用它时是只读的）
sumimi mcp --db ./sumimi/data.duckdb

# 在客户端里注册它
claude mcp add sumimi -- sumimi mcp --url http://127.0.0.1:3000 --token '...'
```

**没有会改东西的工具**：它不会建站点、不会改设置、不会裁数据、不会删任何东西
。这个服务器能看、能数、能记 —— 别的都不会。它返回的每个数字都来自面板跑的那些
同一批报表，所以 agent 和站主不可能看到不一样的数字。

## JSON 输出

每个命令都收 `--json`，写脚本的时候要的就是它：

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --json | jq '.[0].url'
```

```
[
  {
    "name": "/posts/hello",
    "url": "/posts/hello",
    "value": 312
  },
  {
    "name": "/posts/world",
    "url": "/posts/world",
    "value": 254
  }
]
```

## 凭据

HTTP 模式下，你给了 `--username` 和 `--password` 之后，token 会缓存在 `~/.config/sumimi/credentials.json`，权限 `0600`，之后的命令
就不用再输一遍密码。传 `--token` 可以完全绕过这个缓存。

```
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a...
sumimi summary --url http://127.0.0.1:3000 3f2a...   # 用的是缓存里的 token
```

`login` 子命令做的是同一件事，只是提前做：它拿凭据跟服务器对一遍，然后存起来。

```
sumimi login http://127.0.0.1:3000 --username admin
# 省略 --password 时会交互式地问密码
credentials saved to /home/you/.config/sumimi/credentials.json
logged in to http://127.0.0.1:3000
```

## 安全规则

- CLI 以**只读**方式打开本地数据库，`prune`、`erase`、`compact` 和 `seed` 除外。
- 它绝不写服务器正打开着的数据库。
- 破坏性的操作作用在数据库文件上，所以要服务器先停下来。服务器开着的时候要删一个
  站点，就用 API（`DELETE /api/websites/:id`），它跟别的东西一样受同一套授权管着。
- 输出会被截到 `--limit` 行（默认 50，上限 1000），这样一条手滑的命令不会把你的终端刷
  爆。`export` 不管 `--limit`，它最多要 10000 行。

## 例子

### 昨天访问最多的页面

```
sumimi pages --db ./sumimi/data.duckdb 3f2a... --from 2026-01-14 --to 2026-01-15
```

### 导出一份周报 CSV

```
sumimi export --db ./sumimi/data.duckdb 3f2a... pages --format csv --from 30d > last-30-days.csv
```

### 数每天的独立访客

```
sumimi timeseries --db ./sumimi/data.duckdb 3f2a... --from 7d --json | jq 'map(.value)'
```

### 盘一盘一个跑着的服务器

```
sumimi websites --url http://127.0.0.1:3000 --username admin --password '...'
sumimi summary --url http://127.0.0.1:3000 --username admin --password '...' 3f2a... --from 30d
```

### 一个可以看看的演示数据库

```
# 写数据库的时候服务器必须停着
sumimi seed --db ./demo.duckdb --days 30
sumimi serve --db ./demo.duckdb --port 3000
```

`sumimi` 命令行是原创作品，跟 Sumimi 其余部分一起以 Apache-2.0 授权发布。所有授权都
记在 `assets/CREDITS.md` 里。

---

`sumimi` 命令行是原创作品，跟 Sumimi 其余部分一起以 Apache-2.0 授权发布。
      所有授权都记在 `assets/CREDITS.md` 里。
