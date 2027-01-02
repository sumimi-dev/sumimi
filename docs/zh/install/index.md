---
title: 安装
description: 一条命令用 Docker 装上 Sumimi，或者直接下载单个自包含的可执行文件。它会自己向 Let's Encrypt 申请证书，挂了以后自己把自己拉起来。
og_description: 一条命令用 Docker 装上 Sumimi，或者直接下载单个自包含的可执行文件。它会自己向 Let's Encrypt 申请证书，挂了以后自己把自己拉起来。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: 两种跑法：一个容器，或者一个文件。两种拿到的都是同一个服务器 —— 而且两种都会
              自己去向 Let's Encrypt 要一张证书，所以在第一次页面浏览之前，你不用装 certbot、
              不用配续期定时任务、也不用架反向代理。
heading: 安装
nav: 安装
article: docs-body
---

## 1. Docker —— 默认的玩法 {#1-docker--the-default}

一条命令，一个卷，一个容器。镜像里带着可执行文件、仪表盘前端和这份文档 —— 跟发
行包里发的是同一份东西。

```
docker run -d --name sumimi \
  --restart unless-stopped \
  -p 3000:3000 -p 443:443 \
  -v sumimi-data:/data \
  -e SUMIMI_SSL_DOMAIN=stats.example.com \
  -e SUMIMI_SSL_EMAIL=you@example.com \
  ghcr.io/sumimi-dev/sumimi:latest
```

每一段是干什么用的：

| 这一段 | 它做什么 |
| --- | --- |
| `--restart unless-stopped` | 容器死了 Docker 会把它拉回来。这跟 Docker 之外那个监管进程（supervisor）干的是同一件事 —— 服务器会被重启，而不是烂在那儿。 |
| `-v sumimi-data:/data` | 实例目录：事件、账号、证书都在里面。这是唯一需要备份的东西，也是搬服务器时唯一要带走的东西。 |
| `-p 3000:3000` | 仪表盘和 API。想让公网上只开 443 端口，就在它前面放一个反向代理。 |
| `-p 443:443` | 证书要用：Let's Encrypt 的 TLS-ALPN-01 验证得能连到这个进程。只有当你在别的地方终止 TLS 时，才可以省掉它。 |
| `SUMIMI_SSL_DOMAIN` | 证书签发给哪个域名。它必须指向这台主机。不设的话服务器就走明文 HTTP。 |

也可以用 compose，那不过是把同样的东西写进一个文件：

```
docker compose up -d
```

容器以非特权用户（uid 10001）运行，读的是**它自己**的内存上限，不是宿主机那
个 —— 所以限定在 512 MB 的容器就按 512 MB 来算自己的用量。仪表盘前端由容器自己
提供（`SUMIMI_APP_URL=/app`），所以整套东西一个外发请求都不需要。内存分配器也调好了（`MALLOC_MMAP_THRESHOLD_=65536`），这一
项值**峰值的 12% 到 21%** —— 下面那一项写的是峰值移动的符号。

> 拉取被拒，或者镜像比你想要的版本旧 —— 自己构建
>
> 发布它的工作流在仓库里（`.github/workflows/publish-container.yml`），每个发行
> tag 都会跑一遍。拉取被拒、或者镜像比你想要的版本旧的时候，你自己构建 —— 第一次
> 要花点时间，因为 DuckDB 是从源码编的：
>
> ```
> docker build -t sumimi:local .
> docker run -d --name sumimi -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

## 2. 二进制 —— 不需要容器运行时

不想跑容器的话，整个产品就是一个可执行文件。DuckDB 是**静态**链进去的：引擎
编进了二进制里，所以没有 `libduckdb.so` 要发，不用设 `LD_LIBRARY_PATH`，也不用配加载器。

### 取发行包

| 文件 | 它是什么 |
| --- | --- |
| `sumimi` | 那一个可执行文件：分析服务器（采集 API、统计 API、认证、仪表盘外壳和采集器）加上分析命令行。一个自包含的可执行文件 —— DuckDB 编译在里面。`sumimi serve …` 起服务器，其余子命令都是分析器。 |
| `sumimi-server` `sumimi-client` | 指向 `sumimi` 的符号链接，给喜欢写明确名字的人用。程序靠被调用的名字决定自己的模式，所以 `sumimi-server serve` 和 `sumimi-client summary` 都能跑。没有别的东西要下载。 |
| `js/` | 仪表盘前端文件：`sumimi-app.js` 与 `sumimi.css`。这个目录里**没有采集器** —— 采集器编进了服务器二进制，永远由后端在 `/sumimi.js` 上提供。前端默认走 CDN，你设了 `SUMIMI_APP_URL=/app` 就从这里出。 |
| `docs/` | 这份文档站，由服务器在 `/docs` 上提供。 |

### Linux（x86-64）

```
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
ls -l
```

你现在应该能看到 `sumimi`、`sumimi-server` 和 `sumimi-client` 两个符号链接、`js/` 和 `docs/`。

**Linux 产物需要什么：**glibc 2.38 或更新的 C 库，以及 GCC 12 或更新的 C++
运行时（`GLIBCXX_3.4.30`），也就是 Ubuntu 24.04、Debian 13、Fedora 39 及更新。**在更老的发
行版上程序起不来**，而且它会告诉你它要哪个版本。那台机器上用 [容器镜像](../../zh/blog/the-linux-floor/) 吧，它自带那
些库。[底线那篇](../../zh/blog/the-linux-floor/) 里有查一个二进制的两条命令，以及我们为什么选了这条路。

### macOS（Apple silicon）

```
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-macos-arm64.tar.xz | tar xJ
```

目录结构一样，规矩也一样：可执行文件在 macOS 上同样是自包含的，所以没什么要拷
到旁边的。

### Windows

Windows 的压缩包跟别的平台一样是 `tar.xz` —— Windows 自带 `tar`。

```
# x86-64 那份；ARM64 那份是 sumimi-windows-arm64.tar.xz
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-windows-amd64.tar.xz -o sumimi.tar.xz
tar xJf sumimi.tar.xz
```

包里有 `sumimi.exe`、`js/` 目录与许可文件。文档在 [sumimi.dev/zh/docs](https://sumimi.dev/zh/docs)；实例从可执行文件旁边的 `docs/` 目录提
供它（有那个目录的话）。Windows 上没有 `sumimi-server` / `sumimi-client` 那两个符号链接 —— 跑 `sumimi.exe serve` 是服
务器，其他子命令是命令行。

### 从源码编译

你要是想自己编 —— 比如对上某种不常见的架构 —— 就需要一套 Rust 工具链。第一次构
建会把 DuckDB 从源码编一遍，要花点时间；之后就好了。

```
git clone https://github.com/sumimi-dev/sumimi.git
cd sumimi
cargo build --release
# the executable lands in target/release/sumimi
```

### 装上可执行文件

```
# the one executable: the server and the analysis CLI
sudo install -m 0755 sumimi /usr/local/bin/

# optional: the explicit-name symlinks, if you prefer them
sudo ln -sf /usr/local/bin/sumimi /usr/local/bin/sumimi-server
sudo ln -sf /usr/local/bin/sumimi /usr/local/bin/sumimi-client

# optional: the js/ and docs/ directories, for the dashboard frontend
# served by the backend itself and for the docs site at /docs
sudo install -d -m 0755 /opt/sumimi
sudo cp -r js docs /opt/sumimi/
```

`js/` 和 `docs/` 这两个目录是可选的。只有当你要让后端自己提供仪表盘前端时才需要 `js/`
（`SUMIMI_APP_URL=/app`）；默认它走 CDN。`docs/` 就是这份文档站，在 `/docs` 上。`/sumimi.js` 上的采集器编进了服务
器二进制，所以两种情况下都有。

> 想要个更小的二进制？
>
> 有一个可选的动态链接版本：`make build-small` 会链上预编译好的 DuckDB 库而不是
> 把它编进去，可执行文件会明显小一圈 —— 代价是得多带一个文件。这种情况下
> `libduckdb.so`（macOS 上是 `libduckdb.dylib`）得放在二进制旁边，还得告诉加载器
> 去哪儿找它。默认发行版是静态的，所以只有你从源码构建时才用得上这个。

## 3. 跑起来 —— 当服务，不用 root

`sumimi service start` 让服务器跑在一个**监管进程**（supervisor）下面：另一个进程，盯着服务器，
死了就把它拉回来。之所以是两个进程，是因为被内核杀掉的进程 —— OOM killer、段错
误 —— 自己没法重启，而这件事承诺的重点就是：流量尖峰别把整台机器带下去。

这东西不用装。没有 systemd unit，没有 init 脚本，不要 root：监管进程就是同一个
可执行文件，在自己的进程组里起来，它管的东西全都住在实例目录里 —— 所以它跑在装
它的那个用户名下。

```
# start it, with a domain: the certificate is issued for it
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com

# what is it doing?
sumimi service status --dir ~/sumimi

# stop it
sumimi service stop --dir ~/sumimi
```

这四条命令就是全部的接口：

| 命令 | 它做什么 |
| --- | --- |
| `sumimi service start` | 起监管进程，监管进程再起服务器。已经起过就不肯再起一次。 |
| `sumimi service status` | 在不在跑、跑了多久、重启过几次、日志在哪儿。 |
| `sumimi service stop` | 让服务器优雅关闭 —— 写入器落盘，实例存储做 checkpoint —— 然后等它退完。 |
| `sumimi service restart` | 停掉再起，参数不变。 |

实例目录里放的是数据和状态：

```
~/sumimi/
├── data.duckdb          the sites and the bookkeeping
├── data.sites/          the events — one file per site
│   └── s_<site>.duckdb
├── instance.sqlite      the accounts, the log, the imports, the cache
├── acme/                the TLS certificate cache
├── jwt-secret           the signing secret
└── service/
    ├── status.json       the state of the service, rewritten every heartbeat
    ├── log               the server's output
    └── stop              the stop request
```

服务器的输出进 `service/log`，所以 `tail -f` 一下就是日志。如果服务器一直死，监管进程会在状态
里说出来（`restarts`），连着失败五次就放弃，而不是把一个坏掉的东西永远重启下去。

> 更喜欢 systemd，或者想让服务器待在前台？
>
> 两个都行。`sumimi serve --dir ~/sumimi --domain stats.example.com` 让服务器跑
> 在前台；[自托管指南](../self-host/)里给了一份 systemd unit，给那些想让系统来管
> 服务器的人。

## 4. 证书

在便宜的 VPS 上，通常最耗时间的就是这一步，所以 Sumimi 自己干了。有了域名，服
务器通过 ACME 向 **Let's Encrypt** 要证书，在后台续期 —— 没有 certbot，没有
续期定时任务，没有 `acme.sh`，也没有一个只管 TLS 的反向代理。

```
# in the foreground
sumimi serve --dir ~/sumimi --ssl stats.example.com --ssl-email you@example.com

# or as a service
sumimi service start --dir ~/sumimi \
  --domain stats.example.com --email you@example.com
```

有两件事得成立：域名得指向这台主机，443 端口得能连到 Sumimi 进程 —— 验证方式是
TLS-ALPN-01，所以握手本身得能到。如果前面有一个终止 TLS 的反向代理，就用代理自
带的 ACME 支持；[自托管指南](../self-host/#option-b-a-reverse-proxy-in-front) 里两种都写了。

证书缓存住在实例目录里的 `acme/` —— 跟别的文件一起备份，否则服务器就得重新去要一张
。

## 5. 建管理员账号

服务器只有一个用户：管理员。第一次跑之前先建好，这样密码是你自己定的。

```
sumimi admin --dir ~/sumimi \
  --username admin --password 'a-long-passphrase'
```

你要是省掉 `--password`，它会生成一个强密码，并且只打印**一次**：

```
$ sumimi admin --dir ~/sumimi --username admin
admin user 'admin' ready
password: 8f3c1b9d0e7a4f26b5c8d1e3a9f7b2c4
(store it now — it is not shown again)
```

> 你要跳过这一步
>
> 空库上第一次 `serve` 照样会建管理员账号，用的是 `SUMIMI_ADMIN_USER`（默认
> `admin`）和 `SUMIMI_ADMIN_PASSWORD`。密码没设的话，它会生成一个，并且往日志里
> 打印恰好一次。它从来不明文存下来。

## 6. 那些参数

你最常用到的参数：

| 参数 | 环境变量 | 默认值 | 含义 |
| --- | --- | --- | --- |
| `--dir <path>` | `SUMIMI_DIR` | `sumimi` | 实例目录：事件、账号、日志、导入和缓存都在里面。 |
| `--db <path>` | `SUMIMI_DB` | `<dir>/data.duckdb` | 主数据文件的路径 —— 用它把事件放到比别的东西大得多的盘上。事件本身住在旁边的 `<path>.sites/` 里，每个站一个文件。 |
| `--backend <name>` | `SUMIMI_BACKEND` | `duckdb` | 数据引擎：`duckdb`（默认）、`sqlite`、`postgres` 或 `clickhouse`。四个存一样的表、回答一样的报表；DuckDB 更小，重聚合更快，也更吃内存（写入是峰值，长区间聚合会跟着区间一起长），SQLite 是个普通文件，很多读者可以同时打开，而且一直很小，PostgreSQL 是共享的那个（好几个实例往同一个库里写 —— 用 `SUMIMI_POSTGRES_URL` 指哪儿），ClickHouse 是给几千万行准备的（它读得最快，占地方最少，写得最慢）。**ClickHouse 要 22.11 或更新的版本** —— 那些表用的是那个年代的列类型与压缩编码，老服务器会被一句人话挡下来，而不是一个语法错。 |
| `--host <addr>` | `SUMIMI_HOST` | `0.0.0.0` | 要绑定的地址。 |
| `--port <port>` | `SUMIMI_PORT` | `3000` | 要监听的端口。 |
| `--jwt-secret <secret>` | `SUMIMI_JWT_SECRET` | generated | 签 token 用的密钥。没设的话，第一次跑会随机生成一个，存进实例目录。 |
| `--retention-days <n>` | `SUMIMI_RETENTION_DAYS` | `0` | 默认保留天数。`0` 表示永远留着。**对每个没有自己设保留期的站都生效** —— 删除跟着冷层的导出一起做，所以它自己不需要定时器。 |
| `--region-header <name>` | `SUMIMI_REGION_HEADER` | none | 带地区代码的请求头，比如 `CF-IPCountry`。 |
| `--js-dir <path>` | `SUMIMI_JS_DIR` | `js` | 放仪表盘前端文件的目录。只有当 `SUMIMI_APP_URL=/app` 让后端自己提供前端时才用得上。 |
| `--docs-dir <path>` | `SUMIMI_DOCS_DIR` | `docs` | 放文档站的目录，它在 `/docs` 上提供。 |
| `--ssl <domain>` | `SUMIMI_SSL_DOMAIN` | none | 用 HTTPS，证书通过 ACME 自动获取和续期。`--ssl-domain` 是同一个意思的别名。 |
| `--ssl-email <address>` | `SUMIMI_SSL_EMAIL` | none | 登记在 ACME 服务商那边的联系邮箱。Let's Encrypt 会把到期通知发到那儿。 |
| `--ssl-cache-dir <path>` | `SUMIMI_SSL_CACHE_DIR` | `<instance directory>/acme` | 放 ACME 账号和证书的目录。记得备份。 |
| `--ssl-port <port>` | `SUMIMI_SSL_PORT` | `443` | 设了 `--ssl` 时 HTTPS 用的端口。 |

还有几个设置没有对应的参数 —— 它们只能从环境里设，因为它们是站点的策略，不是服
务器的：

- `SUMIMI_STORE_RAW` —— 要不要存访客的**原始地址和原始 user agent**。默认**关**：留下来的是
  这两样的单向哈希（访客标识）加上那些读数 —— 地区、一级行政区、城市、浏览器、系
  统、设备。设成 `1` 就连原始地址和原始 user agent 一起留；那样的话访客标识可以
  从这一行再算出来，这是站主自己做的隐私取舍。
- `SUMIMI_STORE_BOTS` —— 要不要存**爬虫**的访问。默认**开**：爬虫会留下来，并且被**标记
  **（`bot-ai-…`、`bot-se-…`、`bot-social-…`、`bot-other-unknown`），除非仪表板点名要，被标记的流量不进那些数。设成 `0`
  ，爬虫就在门口被**丢掉**，跟 Umami 一样：那些行压根不存在。这笔交易是：占
  的存储（爬虫的量能是人的一百倍）换「一共来了多少 AI 爬虫」这个问题还能不能问
  —— 丢了以后，过去那一段这个问题就没答案，只有之后才有。
- `SUMIMI_KEEP_QUERY` —— 要不要存采集到的 URL 上的查询串。默认**开** —— **Umami 也保留它**，
  所以从 Umami 搬过来的实例收的东西一样，搬完之后数字不会漂。营销参数（UTM）无论
  如何都会被解析出来，剩下的那部分恰恰是 session token 之类个人数据爱待的地方。
  设成 `0` 就丢掉原始查询串（Plausible 丢）。
- `SUMIMI_STORE_TITLES` —— 要不要存页面标题。默认**开** —— 标题是站点自己的内容；设成 `0` 就不存
  （Plausible 压根不收这个）。
- `SUMIMI_STORE_REFERRER_PATH` —— 要不要存来源站（referrer）的路径（除了主机名）。默认**开**；设成 `0`
  就只留主机名 —— 来源站分解本来也是按它分组的。
- `SUMIMI_STORE_REFERRER_QUERY` —— 要不要存来源站的查询串。默认**开** —— **Umami 也保留它**，所以从
  Umami 搬过来的实例收的东西一样。那是来源站里可能带着某个人的数据的那部分（
  session token、搜索词），也是 Plausible 丢掉的：设成 `0` 就丢掉。
- `SUMIMI_STORE_CLICK_IDS` —— 要不要存广告点击 id 的*值*（`gclid` 之类）。默认**开**，**跟 Umami 一样
  ** —— 搬一次家不该改变收什么。这个值唯一的用处是在采集那一刻分清付费搜索和自
  然搜索，之后它就是某个人的标识了：设成 `0` 就丢掉值（Plausible 只留参数名）。
- `SUMIMI_WARN_DISK_PERCENT` —— 磁盘什么时候要被提一句：可用空间低于这个百分比就报警。默认 **30**，而
  且*在还有余量的时候就报* —— 磁盘满了，实例早就停了。
- `SUMIMI_WARN_MEMORY_PERCENT` —— 内存什么时候要被提一句：占用的比例超过这个百分比就报警。默认 **80**。
- `SUMIMI_STORE_COORDINATES` —— 要不要存这次访问的经纬度。默认**关**；存的是地区、一级行政区和城市，
  报表也是按它们分组。
- `SUMIMI_STORE_WEB_VITALS` —— 要不要存 web vitals（LCP、INP、CLS、FCP、TTFB）。默认**关**。关着的时
  候，页面隐藏时那个浏览照样照发，只是丢掉这五个 vitals 字段，那次浏览照样记下来
  ，只是不带它们。默认关是因为 vitals 是站点自己的性能，不是每个安装都要留的东西
  ；设成 `1` 就存（Plausible 没这东西）。
- `SUMIMI_STORE_SESSION_START` —— 要不要在每一行上都存这次会话的起点。默认**开**：访问时长就是从这儿开
  始算的。
- `SUMIMI_STORE_LANGUAGE` —— 要不要存访客的语言。默认**开**（仪表盘拆流量时的一个维度）；Plausible
  压根不存它。
- `SUMIMI_STORE_SCREEN` —— 要不要存屏幕分辨率（除了设备类别）。默认**开**；Plausible 只存设备类
  别。
- `SUMIMI_SESSION_KEY` —— 访客 id 的密钥从哪来：`generated`（默认 —— 实例第一次跑时自己造一个，存进实例旁
  边的 `session-key`）、`custom`（你自己带一个：把 `SUMIMI_SESSION_KEY_FILE` 指向它，或者设 `SUMIMI_SESSION_KEY_VALUE`），或者 `none`（旧的那种
  无密钥推导 —— 每台服务器上同一个标识，而且任何知道访客地址和 user agent 的人都
  能算出来）。
- `SUMIMI_SESSION_KEY_FILE` —— 当 `SUMIMI_SESSION_KEY=custom` 时，放你自己那份密钥的文件。文件是更安全的形态：值不进环境变量，
  那里机器上任何东西都读得到。
- `SUMIMI_SESSION_ROTATION` —— 密钥什么时候换：`never`（默认 —— 访客的标识跨天不变，这样一段时间窗口里的访
  客数才是真实的人数），或者一个周期，比如 `day`、`7d` 或 `30d`。只有实例自己造的密钥
  才能换。
- `SUMIMI_SESSION_SCOPE` —— 站点没说什么的时候，访客 id 在什么范围里推导：`site`（默认 —— 同一个访客在
  你的两个站上是两个标识）、`instance`（一个实例里的几个站可以合并），或者你自己写的词
  （共用这个词的站可以合并，不管它们跑在哪儿）。
- `SUMIMI_APP_URL` —— 仪表盘前端（`sumimi-app.js` 和 `sumimi.css`）的基地址。它默认是 `https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js`，所以前端默认走 CDN，后
  端只发一个很小的 HTML 外壳。设成 `/app` 就改成由后端自己 `js/` 目录里的文件提供前端
  —— 隔离网络的机器上要这么配，容器镜像也是这么干的。采集器（`sumimi.js`）由后端自己提供
  ，这个设置管不着它。

还有几个环境变量调的是进程而不是数据：

- `SUMIMI_DUCKDB_MEMORY_LIMIT`（默认 `RAM / 2`）—— DuckDB 的内存上限，单位是字节。512 MB 的机器拿到 256 MB，
  1 GB 的机器拿到 512 MB。这是上限，不是分配额：在最小的受支持机器上整个进程保持
  在 512 MB 以下，在 1 GB 的机器上保持在 1 GB 以下 —— 每天那次内存预算作业都会断
  言这两条。你可以自己设；我们建议的下限是 128 MB，到底要多少取决于你手里有多少
  历史数据。
- `SUMIMI_MAX_QUEUE`（默认 `100000`）—— 内存里最多能缓冲多少个事件，超了就丢最老的。
- `SUMIMI_FLUSH_INTERVAL_SECS`（默认 `2`）—— 写入器多久往磁盘提交一批。
- 这些设置在 v0.2.0 之前叫 `SUMAMI_*`。旧名字还能用 —— 不少人的 `.env` 文件和 systemd unit
  里写着它们 —— 但两个都设的时候新名字说了算。下次动这个文件的时候记得改过来。
- `SUMIMI_UPTIME_INTERVAL_SECS`（默认 `60`）—— 多久查一次各站点的在线状态。`0` 把检查关掉。
- `SUMIMI_UPTIME_TIMEOUT_SECS`（默认 `10`）—— 一个站点要多久才算下线。
- `SUMIMI_CACHE_STALE_SECS`（默认 `30`）—— 缓存的报表可以有多旧。写入器每两秒左右提交一次，所以只认当前
  这一版数据的缓存在忙的站上永远命中不了；有了这个窗口，屏幕上的数最多旧这么久，
  而查询跑一次就够，不用跑一百次。`0` 的意思是「只在数据没变的时候」。
- `SUMIMI_JWT_SECRET_FILE` —— 一个放 token 密钥的文件路径，如果你更想让它别待在环境变量里。
- `MALLOC_MMAP_THRESHOLD_=65536` —— 这不是 Sumimi 的设置，但比其他所有设置加起来都值钱：它让 glibc 把大块释
  放内存的页还给操作系统，而不是自己留着，这能省下**峰值的 −12% 到 −21%**，代
  价是大约 5% 的吞吐。容器镜像里设了它；裸机上你也设一下。macOS 上它不起作用。

`admin` 这个子命令有自己的参数 —— `--username`（`SUMIMI_ADMIN_USER`，默认 `admin`）、`--password`（`SUMIMI_ADMIN_PASSWORD`）和 `--db`（`SUMIMI_DB`）。
还有一个子命令 `config`，把解析出来的配置打印出来就退出。

## 7. 建一个站点

登录，建一个你想量的站点。站点 id 是采集器要用的东西。

```
# log in
curl -s -X POST http://127.0.0.1:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"a-long-passphrase"}'
# {"token":"eyJ...","user":{"id":"...","username":"admin","role":"admin",...}}

# create a website
curl -s -X POST http://127.0.0.1:3000/api/websites \
  -H 'content-type: application/json' \
  -H "authorization: Bearer $TOKEN" \
  -d '{"name":"My Blog","domain":"blog.example.com"}'
# {"id":"3f2a...","websiteId":"3f2a...","name":"My Blog",...}
```

`domain` 字段是可选的，但有用：设了之后，采集器可以配域名而不是 id，服务器也能拒掉
那些打到它不认识的站上的访问。

## 8. 装采集器

服务器自己在 `/sumimi.js` 上提供采集器 —— 它编进了二进制，所以不管你把 `SUMIMI_APP_URL` 设成什么，它
都在。把下面这段放进每个你想量的页面的 `<head>` 里：

```
<script defer
  src="https://your-sumimi-host/sumimi.js"
  data-website-id="3f2a..."></script>
```

整个接入就这样完了。页面一加载，浏览事件自动发出去。还有别的装法 —— 自托管、走
CDN、一次挂好几个站 —— 都在 [采集器指南](../tracker/) 里。

## 9. 看数

打开 `http://127.0.0.1:3000/`，用管理员账号登录。仪表盘是一个很小的 HTML 外壳，它去加载前端
JavaScript。默认这个前端来自 CDN（`https://cdn.jsdelivr.net/gh/sumimi-dev/sumimi@main/js`），所以后端不带任何前端代码；设 `SUMIMI_APP_URL=/app` 就改
成由后端自己的 `js/` 目录提供。`/sumimi.js` 上的采集器永远由后端自己提供。

你也可以直接从数据库文件里读同一批数。站号是服务器给你的那个完整 uuid —— 跑
`sumimi websites` 能列出这个实例里所有站的 id：

```
# 这个实例里所有站的 id
sumimi websites --db ~/sumimi/data.duckdb

# 然后读数
sumimi summary --db ~/sumimi/data.duckdb 3f2a1b6c-9d4e-4a71-8f0c-2e5b7d9a1c34
sumimi pages --db ~/sumimi/data.duckdb 3f2a1b6c-9d4e-4a71-8f0c-2e5b7d9a1c34 --limit 10
```

[命令行参考](../cli/) 列着每一个子命令和每一个参数。

## 只想先看看？

要看仪表盘跑起来，不一定非得有站点。`sumimi seed` 会往一个数据库里灌合成的演示流量 —— 编
出来的页面、编出来的访客、一条看着像真的的流量曲线 —— 这样你不用把真站指过去就
能把整套装一遍：

```
# the server must be stopped while the database is written
sumimi seed --db ./demo.duckdb --days 30

# then start it on the demo database
sumimi serve --db ./demo.duckdb --port 3000
```

打开 `http://127.0.0.1:3000/`，用管理员账号登录（第一次启动会把密码打印一次）。灌进去的站点叫
"Example Blog"。[命令行参考](../cli/#seed) 里有这些参数。

## 接下来

- [在便宜的 VPS 上自托管](../self-host/) —— 服务、TLS、防火墙和备份。
- [采集器的各种装法](../tracker/) —— 自定义事件、自托管、CDN、多个站。
- [隐私与数据保护](../privacy/) —— 存了什么、拒了什么、怎么抹掉。
- [常见问题](../faq/) —— 常见毛病和怎么解决。

Sumimi 是一个独立的开源项目，是 Umami 的开源替代品，并实现了 Umami v2 的 HTTP
API。以 Apache-2.0 授权。

---

Sumimi 是一个独立的开源项目，是 Umami 的开源替代品，并实现了 Umami v2 的
      HTTP API。以 Apache-2.0 授权。
