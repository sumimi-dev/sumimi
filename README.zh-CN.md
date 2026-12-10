# Sumimi（数咪咪）

> **装得进便宜小鸡 VPS 的网页分析。**
> **默认比 Umami 少 27.4 倍的盘 —— 开了冷层是 57.5 倍** ·
> **比 Plausible CE 少 1.8 倍** · **每秒 20,000 个请求，256 MB 的预算装得下**

Sumimi 采集你站上的页面浏览，并在面板里给你看。它是**一个二进制加一个目录** —— 不要外挂
数据库，不要云账号，不要遥测 —— 接口**兼容 Umami v2**，官方的 Umami 面板与 tracker 原样就能用；
已经有的数据可以用 `sumimi migrate umami --pg <url>` 搬过来。

> v0.2.0 之前它叫 **sumami**。老的 tracker 地址（`/sumami.js`）、老的环境变量（`SUMAMI_*`）
> 与老的 crate 都还能用 —— 只是现在叫 Sumimi。

- **Rust + Axum + Tokio** —— 一个自包含的二进制，空闲时约 42 MB 内存。
- **兼容 Umami v2 的接口** —— 现成的 tracker 与面板不用改。
- **隐私优先** —— 不要 cookie，不要指纹，**原始 IP 从不落盘**，遵守 DNT 与 Global Privacy
  Control，采集到的 URL 默认去掉 query string。
- **四个后端** —— 默认 DuckDB；ClickHouse、PostgreSQL、SQLite 在你有理由的时候用。同一套表、
  同一套报表、同一批数。
- **一个开源的、高性能的 Umami 替代品。**

版本 0.8.0。它是 `0.x`，接口还会动；要盯的是 tracker 地址与 HTTP 接口。

---

## 为什么是 DuckDB：把数摆出来

这一半的胜利不是引擎给的。大约一半的差距来自列存 —— 一个面板只读一列、跨几百万行，剩下的
丢掉 —— 另一半来自我们只留**一张没有索引的事实表**，而 Umami 有三十个索引。

一份数据、一台机器、一轮 —— 999,890 次访问、2,439,233 次浏览、2,767,665 行事件 —— 灌进每个引擎，
再读回来。

| 引擎 | 盘上 | 每浏览 | 批量写 | 100 次小批写 | summary | top pages |
|---|---:|---:|---:|---:|---:|---:|
| **Sumimi —— DuckDB + Parquet 冷层** | **50.8 MB** | **21 B** | 35.1 s | **88.1 s** | 114 ms | 25 ms |
| Sumimi —— 只有热层（默认安装就是这样） | 121.4 MB | 50 B | **20.6 s** | 98.2 s | 87 ms | **10 ms** |
| Sumimi —— ClickHouse | 65.7 MB | 27 B | 43.1 s | 1,025.2 s | 20 ms | 19 ms |
| Plausible CE（ClickHouse） | 92.3 MB | 38 B | 26.6 s | 889.5 s | **17 ms** | **17 ms** |
| Sumimi —— SQLite | 1,072.0 MB | 439 B | **4.9 s** | **23.7 s** | 1,714 ms | 470 ms |
| Sumimi —— PostgreSQL | 1,110.6 MB | 455 B | 11.0 s | 58.3 s | 1,860 ms | 295 ms |
| Umami v3（PostgreSQL） | 3,406.0 MB | 1,396 B | 87.1 s | 112.2 s | 996 ms | 1,995 ms |

**单位是「页面浏览」。** 一次访问（visit）就是一个会话；在这份数据上一次访问平均带 2.44 次
浏览，所以要乘的是浏览数，不是访问数。「100 次小批写」是照着流量形状的写：同一批行拆成 100 次
小写。这就是你的站点被访问时的样子，也是决定「产品是不是感觉慢」的那一栏。

**每个引擎给出的数都与数据集自己的真值一致** —— 846,147 次浏览、284,908 位访客、347,013 次
访问 —— 只有两处诚实的例外：Plausible CE 的访客数是近似值（差 0.28%），它的跳出率与会话时长
按另一套规则算，所以那两栏不可比。

### 这张表的三种读法

**对 Umami —— 默认少 27.4 倍的盘，开了冷层少 57.5 倍。** 两个数都是在一个真的 Umami
v2.20.2 PostgreSQL 库上量的（量之前 vacuum 过）：**12.1 GB**，每行 1,765 字节。同一批数据在
DuckDB 自己的文件里是 473.8 MB —— 27.4 倍。封成 Parquet 分片（冷层干的事）是 **225.6 MB**，
每行 30.7 字节：**57.5 倍**。两点要说明：这个比较把 Umami 的 36 字符 UUID 改写成了我们自己的
id 布局；而把索引与多出来的表都剥掉、只比行的数据本身，是 **4.6 倍** —— 这是这个说法的下限。

在上面那一轮的基准里是 50.8 MB 对 3,406 MB —— **67 倍** —— 而且 summary 快 8.7 倍
（996 ms → 114 ms），top pages 快 80 倍（1,995 ms → 25 ms）。

**对 Plausible CE —— 少 1.8 倍的盘，写路径快 10 倍。** 92.3 MB 对 50.8 MB，照流量形状的写
88 秒对 889 秒。Plausible 自己的读是全表最快的（17 ms）—— 那正是冷层换来的，是一笔交易，
不是白拿的。

**两个口径要分开。** 上面的倍数比的是**整库**（总字节 ÷ 浏览数），带着固定开销。而**多一行**的
边际成本 —— 也就是下个月的流量要花多少 —— 是 PostgreSQL 的 4,750 字节对 DuckDB 的 55.6 字节：
**合成数据上 85 倍，真实站点上约 50 倍**，取决于你的 URL 与标题重复多少。这是两个问题，两个答案。

### 那些字节去了哪里

**行存对这份数据是错的形状。** 一个面板只读一列、跨几百万行，剩下的丢掉；行存留着整条记录，
因为记录是被整条整条读的。它还有每行的开销 —— 行头、null 位图、对齐 —— 外加索引，而列存一个
索引都不需要。在一份真的 100,000 次浏览的 Umami 数据上量过：**68% 的空间是索引**。在上面那个
12.1 GB 的库上是 83%。一个 B-tree 的索引项，里面的值是唯一还是重复一百万次，都要 50–70 字节。

**一张事实表，表上没有索引。** Umami 把会话属性放在单独的键值表里（一个会话一个属性一行），
事件属性放在 EAV 表里（一个事件一个属性一行）。两者都是「大部分重复的短字符串」的表，而且
每一次浏览都要再写一遍。Sumimi 从事件表里推会话与访客，两样都不另存。

**排序键。** 行按日、再按 `visit_id`（我们对会话的叫法）、再按 `event_id` 排 —— 一个访问的行
落在了一起，冷层里 **99.9% 的访问是连续的**。这是压缩起作用的原因：同一个键在冷层那个文件里
值 **8.5%**，在 DuckDB 自己的文件里约值 1.6%。这个顺序是设计决定，不是可调旋钮：日排在前面，
因为分区边界只能是日。

**冷层。** 老一点的日子封成 Parquet 分片放在数据文件旁边，报表把热库与分片当成一张表来读。
换来的是**盘上少 58%**，代价是读慢 —— summary 慢 1.3 倍，top pages 慢 2.5 倍。盘紧就开着，
面板必须快就关着。**默认是关着的**（`SUMIMI_COLD_INTERVAL_SECS=0`）；设成 `3600` 就每小时封一次。
这一个环境变量就是 27.4 倍与 57.5 倍的差别。

**一站一个文件。** 查一个站只读这个站的行，不读所有人的。在十个各一百万行的站上量过：
summary 从 27.7 ms 降到 14.4 ms，分解从 4.8 ms 降到 0.6 ms，缓冲区管理器从 211 MB 降到 39 MB。

### 这些数没有说的部分

- Umami 的字段比我们多 —— 同一批流量它的字段集是我们的 3.3 倍 —— 所以差距里有一部分是形状，
  不只是引擎。
- 与竞品的对比跑的是私有仓里的那套程序，公开仓带的是内存那一组扫测，不是这张表。时间是在一台
  **不独占**的 16 核 Mac 上量的；同一个问题跑两遍能差 15%–38%。时间那一栏当数量级读，
  字节那一栏当准数读 —— 字节是多少就是多少。
- 冷层省下的盘是用读的延迟换来的，所以上面那张表里 DuckDB 留了两行。
- 每个数的方法、机器与限度在博客里 —— [为什么是列存](https://sumimi.dev/blog/why-duckdb/)、
  [为什么四条后端](https://sumimi.dev/blog/why-four-backends/)、
  [能扛多少流量](https://sumimi.dev/blog/how-much-traffic/)。

---

## 它对小机器做了什么

| 档 | 机器 | DuckDB 的上限 | **整个进程**必须低于 |
|---|---|---:|---:|
| **minimum** | 1 vCPU / 512 MB | 128 MB | **256 MB** |
| **recommended** | 1 vCPU / 1 GB | 256 MB | **512 MB** |

DuckDB 只拿机器内存的四分之一，任何情况下不超过 256 MB：它自己的默认是内存的 80%，在 512 MB
的机器上是 410 MB —— 足够把操作系统饿得什么都不剩。这个上限卡的是**缓冲区**，不是数据：长查询
流式地读，溢写到磁盘。

这个承诺是被检查的，不是许愿。每天一个 CI 任务在 Linux 上量进程的高水位，超出所在档的上限
就把构建判失败。

一个请求就是一个 beacon —— 一次浏览。下面这张表每一行都是**全新的服务**的峰值 RSS，取自
`/proc/self/status` 的 `VmHWM`，机器是 2 vCPU 的 Linux，每个速率跑两遍：

| 报的速率 | 峰值 RSS | 引擎占的 | 装得下吗 |
|---|---:|---:|---|
| 5,000/s | 110 MB | 2 MB | minimum 档，余 146 MB |
| 10,000/s | 115 MB | 2 MB | minimum 档，余 141 MB |
| **20,000/s（默认的准入速率）** | **182 MB** | 3 MB | minimum 档，余 74 MB |
| 40,000/s | 182 MB | 3 MB | minimum 档 —— 到顶了 |

这里有两件事要读。峰值不再随速率往上爬：一个请求花多少内存不是请求的属性，是「churn」
（请求进出的频率）的属性。而采集器前面那个速率限制是一道**闸** —— 服务端每秒准入那么多请求，
其余的用 503 拒掉 —— 所以曲线在它之上是平的，因为多出来的被拒了，不是流量不要钱。

这些峰值是 2 核上的回环（loopback）。**单核推出来大约是每秒 10,000 个请求，真网络上是大约 8,000**
—— 那是该拿来规划的数，也是最值得自己设的那个：

```bash
SUMIMI_MAX_ADMIT_RPS=8000     # 单核、真实网络上的机器
```

真网络上同样的速率要多花大约五分之一的内存；那是在下面那五个修复之前量的，没有再端到端
重测 —— 这也是默认值值得自己设一遍的原因之一。

---

## 四个后端，一套形状

四者存同样的表、跑同样的报表、给出同样的数 —— 一致性测试把每一个都逐字段跟数据集自己算出来的
真值比。换后端不是重写，只是换另一个引擎读同样的行。上面那张表就是各自的价钱。

**大多数人用默认的就行。** 另外三个存在，是因为有些人本来就在跑那个数据库。

- **DuckDB —— 默认。** 一个文件，不用跑服务：装下来的是一个可执行文件和一个目录，没有数据库
  进程要看着，没有端口，没有连接串。它**盘上最小**，**写路径最快**（88 秒对 ClickHouse 的
  1,025 秒），而写路径正是「站点被访问时产品是不是感觉慢」的决定因素。它的代价是内存，而且
  这笔账明明白白摆在那里：DuckDB 的内存随聚合的范围增长，所以上限是显式设的
  （`SUMIMI_DUCKDB_MEMORY_LIMIT` —— 机器内存的四分之一，任何情况下不超过 256 MB）。
- **ClickHouse —— 读是痛点的时候。** summary 比 DuckDB 的热层快 4.3 倍（20 ms 对 87 ms）。
  但它的小批写慢 11.6 倍（1,025 秒对 88 秒），这就是它不是默认的原因：采集器（摄入那条路）
  是以写为主的。
- **PostgreSQL —— 你已经在跑一个的时候。** 机器上已经有集群，就不用再装第二个数据库。代价是
  盘上是 DuckDB（带冷层）的 **21.9 倍**，而且 summary 读起来慢 **16 倍**（1,860 ms 对 114 ms）。
- **SQLite —— 你要一个普通文件的时候。** 别的工具能打开它，SQLite 文件里也存着实例的管理
  元数据。它的写入速度是四个里最快的（批量 4.9 秒、小批 23.7 秒），读是最慢的 —— 盘上 21 倍，
  summary 的延迟是 DuckDB 的 **15 倍**。

有一条与后端有关的提醒：**冷层是 DuckDB 的功能。** PostgreSQL 与 SQLite 没有冷层的读路径 ——
在它们那儿把老日子封成分片，报表对那些日子会直接给 0 —— 所以它们的冷层是关着的。

怎么选：盘不是你的问题、但「面板打开要等一下」是 —— 那是 ClickHouse 的活；你要一个文件、
不要服务 —— 那是 DuckDB；你已经在跑 PostgreSQL —— 就用它；你要别的工具能打开的文件 —— SQLite。

---

## 适合谁 —— 不适合谁

**适合**：一个人或一个小团队、几个站、一台便宜的小鸡 VPS、不要 cookie 的页面浏览分析，
以及一块必须一直很小的盘。

**不适合**：需要 Umami 的小时预聚合的团队（Umami 有，我们没有）、多写的高可用性、
或者别人替你托管的面板。「兼容 Umami v2」说的是 tracker 与面板能对着 Sumimi 用 —— 不等于
功能对等。

**专门对着 Plausible CE 说**：Plausible CE 发的是一整个产品 —— 账号、团队、面板 —— 而 Sumimi 是
你自己跑的一个实例。你得到的是盘与写路径；你让出去的是访客数的精确度（Plausible 的是近似值）
以及它产品的其余部分。

---

## 安装

### Docker —— 默认

一条命令、一个卷、一个容器。镜像里带着可执行文件、面板前端与文档 —— 与发行包是同一份东西。

```bash
docker run -d --name sumimi \
  --restart unless-stopped \
  --memory 512m \
  -p 3000:3000 -p 443:443 \
  -v sumimi-data:/data \
  -e SUMIMI_SSL_DOMAIN=stats.example.com \
  -e SUMIMI_SSL_EMAIL=you@example.com \
  -e SUMIMI_COLD_INTERVAL_SECS=3600 \
  ghcr.io/sumimi-dev/sumimi:latest
```

或者用 compose，就是同一件事写成一个文件：

```bash
docker compose up -d
```

容器以非特权用户运行（uid 10001），读的是**自己的**内存上限而不是宿主机的 —— 所以限制在
512 MB 的容器会按 512 MB 来定自己。面板前端由容器自己提供（`SUMIMI_APP_URL=/app`），
所以整套东西一个对外请求都不发。分配器也已经设好了（`MALLOC_MMAP_THRESHOLD_=65536`），
它值峰值的 12% 到 21% —— 比这个文件里任何别的设置都多。

> 镜像在每个发行 tag 上发布。v0.8.0 那次构建栽在一个过期的锁文件上，所以 `:latest` 里仍然是
> v0.7.0 —— 当前版本请自己构建；第一次比较慢，因为 DuckDB 是从源码编的：
>
> ```bash
> docker build -t sumimi:local .
> docker run -d --name sumimi -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

**每一块是干什么的：**

| 这一块 | 干什么 |
|---|---|
| `--restart unless-stopped` | 容器死了 Docker 把它拉起来。Docker 外面是同一个活儿由 supervisor 干 —— 服务是被重启，不是躺着不管。 |
| `--memory 512m` | 容器自己的上限。服务端读它并据此给自己定档，所以限制 512 MB 的容器就按 512 MB 的机器来定自己。 |
| `-v sumimi-data:/data` | 实例目录：事件、账号、证书。是唯一要备份的东西，也是搬机器时要带走的东西。 |
| `-p 3000:3000` | 面板与 API。只想对外开 443 的话，前面放个反向代理。 |
| `-p 443:443` | 证书要用：Let's Encrypt 的 TLS-ALPN-01 挑战要够得着进程。只有在别处终结 TLS 时才省掉它。 |
| `SUMIMI_SSL_DOMAIN` | 证书签发的域名，要指向这台机器。不设就只讲明文 HTTP。 |
| `SUMIMI_COLD_INTERVAL_SECS=3600` | 把冷层打开：老日子封成 Parquet 分片，盘就小一半。这就是「比 Umami 少 27.4 倍」与「少 57.5 倍」的差别。 |

### 一个文件 —— 不用容器运行时

不想跑容器的话，整个产品就是一个可执行文件。DuckDB 是静态链接的：引擎编进了二进制，
所以没有 `libduckdb.so` 要发，没有 `LD_LIBRARY_PATH` 要设，也没有加载器要配。

```bash
mkdir sumimi && cd sumimi
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
ls -l
```

拿到的是 `sumimi`，以及指向它的 `sumimi-server` 与 `sumimi-client` 两个符号链接，还有 `js/`、
`docs/` 与 `extensions/`（DuckDB 的 httpfs 扩展，远程冷层用）。macOS 用另外两条命令
（`sumimi-macos-arm64.tar.xz`、`sumimi-macos-amd64.tar.xz`）。Windows 的包名带版本号，
没有不带版本号的别名：`sumimi-v0.8.0-Windows-x86_64.zip`。

```bash
./sumimi serve --dir ./sumimi --port 3000
```

**当成服务跑** —— 不用 systemd，不用 root，不用 init 脚本。服务端跑在一个 supervisor 之下：
另一个进程管着它，死了就把它拉起来。给了域名，它会自己去申请 Let's Encrypt 的证书并在后台续。

```bash
sumimi service start --dir ./sumimi \
  --domain stats.example.com --email you@example.com
sumimi service status --dir ./sumimi
sumimi service stop --dir ./sumimi
```

或者从 crates.io 装 —— **crate 发的是 0.3.x 那一线**，所以 `cargo install sumimi` 给的是它，
不是上面的发行版：

```bash
cargo install sumimi            # 服务端与客户端，一个二进制
sumimi serve --dir ./sumimi --port 3000
```

三个 crate 是 `sumimi`（二进制）、`sumimi-service`（库）、`sumimi-cli`（客户端）。都是 Apache-2.0。

### 从源码构建

```bash
git clone https://github.com/sumimi-dev/sumimi
cd sumimi
cargo build --release          # 第一次构建要编 DuckDB：请耐心
```

结果是 `target/release/` 里的**一个**可执行文件：`sumimi`。它既是服务端也是客户端 ——
`sumimi serve …` 起服务，`sumimi summary …` 读数据 —— 因为两半共用同一套 schema、
同一套指标定义与同一份查询代码。

### 装完之后

- **不会自动删任何东西。** `SUMIMI_RETENTION_DAYS` 默认是 0，即全部保留；把它设上，然后跑
  `sumimi prune`，老数据就自己走了。
- **备份实例目录。** 整个灾备就是拷一次目录 —— 拷的时候把服务停掉，因为 DuckDB 的
  write-ahead log 是这个文件的一部分。
- **面板前端默认从 CDN 取**，除非你设 `SUMIMI_APP_URL=/app`。Docker 镜像替你设了；裸二进制
  安装没有设，于是它会为前端发对外请求。

## 第一次跑

一个实例就是一个**目录**：事件、账号与其余的东西都在里面，所以备份、搬走、删除都是对一条
路径的一次操作。

```
sumimi/
├── data.duckdb          站与账务
├── data.duckdb.sites/   事件 —— 一站一个文件
│   └── s_<id>_<hash>.duckdb
├── instance.sqlite      账号、日志、导入、缓存
├── logs/                服务端的日志
└── jwt-secret           签名密钥
```

第一次运行会建管理员账号并**只打印一次**密码。然后：

```bash
# 建一个站
TOKEN=$(curl -s -X POST http://localhost:3000/api/login \
  -H 'content-type: application/json' \
  -d '{"username":"admin","password":"<the printed password>"}' | jq -r .token)

curl -s -X POST http://localhost:3000/api/websites \
  -H "authorization: Bearer $TOKEN" -H 'content-type: application/json' \
  -d '{"name":"My Blog","domain":"example.com"}'
```

把 tracker 放到你的站上：

```html
<script defer src="http://localhost:3000/sumimi.js" data-website-id="<website-id>"></script>
```

开 <http://localhost:3000/> 是面板，<http://localhost:3000/docs/> 是文档。

## tracker，带类型

```bash
deno add jsr:@ljh/sumimi         # 或者：npm install @sumimi/tracker
```

```ts
import { init } from "@sumimi/tracker";

const sumimi = init({ website: "<website-uuid>" });
sumimi.track("signup", { plan: "pro" });
```

tracker 本身还是一份纯 JavaScript，编进了服务端二进制，在 `/sumimi.js` 上提供 —— 包把它注入
进去并把调用转交过来。

## 分析，做成 agent 能调的工具

```bash
sumimi mcp --url http://127.0.0.1:3000 --token '...'   # 或者：--db ./sumimi/data.duckdb
```

`sumimi mcp` 走 [Model Context Protocol](https://modelcontextprotocol.io)（stdio），有**三个
工具**：`sumimi_report`（拿数）、`sumimi_record`（记一个事件）、`sumimi_ask`（用自然语言问）。
**没有管理性的写工具** —— 建站、改设置、删东西，一样都做不了；`sumimi_record` 只写事件，
写进你指定的那个站。

## 命令行

```bash
sumimi websites                              # 本地数据库
sumimi summary <website-id> --from 7d       # 或者 --url https://analytics.example.com
sumimi pages <website-id> --from 24h
sumimi export <website-id> pages --format csv
sumimi gsc import gsc.csv --website <id>    # 一份 Search Console 导出
```

同一批命令既能对着本地 `.duckdb` 文件，也能对着跑着的服务（用管理员账号登录）。见
`service/docs/cli/`。

## 仓库结构

| 路径 | 是什么 |
| --- | --- |
| `service/` | 服务端：采集接口、统计接口、鉴权、写入器、TLS。 |
| `cli/` | 客户端库（`sumimi-cli`）；它的命令在 `sumimi` 二进制里。 |
| `sumimi/` | 门面 crate：服务端与客户端合为一个库。 |
| `tracker/` | tracker 包 —— npm 上的 `@sumimi/tracker`，JSR 上的 `@ljh/sumimi`。 |
| `js/` | 面板前端。tracker 在 `service/js/` 里。 |
| `service/docs/` | 站与文档 —— 在二进制里，所以跟着走。 |

[`AGENTS.md`](AGENTS.md) 是设计文档：架构、接口契约、隐私规矩，以及每次改动都要遵守的约定。

## 开发

```bash
cargo test                                  # 单元 + 集成测试
cargo clippy --all-targets -- -D warnings
cargo run -p sumimi -- serve --dir ./dev --port 3000
cargo run -p sumimi -- --db ./dev/data.duckdb summary <website-id>
```

整套流程在 `AGENTS.md` §7。

## 不加反向代理的 HTTPS

```bash
sumimi serve --dir /var/lib/sumimi \
             --ssl example.com --ssl-email you@example.com
```

服务端用 ACME 自己拿到 Let's Encrypt 的证书并自己续期。挑战是 TLS-ALPN-01，所以 443 端口要
直接够得着 Sumimi；在终结 TLS 的代理后面，就让代理管证书。

## 发行包里有什么

```
sumimi             一个二进制：服务端（`sumimi serve`）与客户端（`sumimi summary`）
js/                面板前端（tracker 编进了二进制）
docs/              文档站
extensions/        DuckDB 的 httpfs 扩展，远程冷层用
LICENSE NOTICE
```

二进制是自包含的（DuckDB 编在里面）—— 拷一个文件就能跑。面板前端默认从 CDN 取，
所以后端不用带着它。

## 试一试

```bash
sumimi serve --db ./demo.duckdb --port 3000   # 打印一次管理员密码
sumimi seed --db ./demo.duckdb --days 30       # 合成流量（先停掉服务）
```

开 <http://localhost:3000/> 登录。

## 文档

完整文档由服务端在 `/docs` 提供，也发布在 [sumimi.dev](https://sumimi.dev/)。

## English

[README.md](README.md) is the same content in English.

## 许可

**Apache-2.0** —— 见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。

用 Apache-2.0 而不是 MIT，因为它明确给出**专利许可**，也因为它是公司法务已经认识的那份许可。
2026-11-04 之前发布的版本是 MIT；那份许可对它们继续有效，此后的都是 Apache-2.0。

Sumimi 用的第三方软件各持自己的许可：DuckDB（MIT）、Axum / Tokio / Hyper（MIT / Apache-2.0）、
rustls（Apache-2.0 / ISC / MIT）。
