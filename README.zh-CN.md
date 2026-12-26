# Sumimi（数咪咪）

> **装得进每月 5 美元小鸡 VPS 的网页分析。**
> **比 Umami 少 57.5 倍的盘 —— 同一批流量，12.96 GB 对 225.6 MB。**

每个分析工具最后都会撞上同样的两堵墙。盘会满，而且永远不把空间还回来 —— 因为流量只增不减。
而面板上每点一下就要重新聚合一遍全部历史，于是面板先卡顿，然后变成等待。

Sumimi 是同一个服务，换成一个**编进二进制里的列式引擎**：一个可执行文件、一个目录。
不要数据库服务，不要 Redis，不要云账号，不要遥测。HTTP 接口**就是 Umami 的**，
所以你已有的面板与 tracker 原样就能用。

- **比 Umami 少 57.5 倍的盘。** 同一批流量，在活的 Umami PostgreSQL 库里要 **12.96 GB**；
  在这里是 **225.6 MB** —— 老的那几天自己封成一份紧凑的 Parquet 归档，报表把两边当成一张表来读。
  在一块 20 GB 的盘上跑几个小站，原来填满它的 1.25 年历史现在能放七十二年 —— 盘不再是你要操心的事。
- **面板一打开就是毫秒。** 面板上要一秒的查询，在这里是毫秒 —— 引擎只读面板要的那一列，
  其余的丢掉。
- **256 MB 内存里每秒 2 万个请求。** 512 MB 的机器就够 —— 就是你每月付 5 美元的那台 VPS。
  整个进程保持在 512 MB 以下，CI 每天查一次。
- **Umami 的数据也带过来。** `sumimi migrate umami --pg <url>` 把历史搬过来，面板与 tracker
  一点不用改。
- **隐私优先。** 不要 cookie，不要指纹，原始 IP 从不落盘 —— 而且面板可以由服务端自己提供，
  所以这个实例不会发出任何带走你数据的对外请求。

---

## 安装

### Docker —— 一条命令

```bash
docker run -d --name sumimi \
  --restart unless-stopped \
  --memory 512m \
  -p 3000:3000 \
  -v sumimi-data:/data \
  ghcr.io/sumimi-dev/sumimi:latest
```

开 <http://localhost:3000/>，用 **admin** 登录 —— 密码在日志里，只打一次：

```bash
docker logs sumimi | grep password
```

一个卷就是整个实例 —— 事件、账号、证书都在里面。备份就是把它拷一份。

加上 `-e SUMIMI_SSL_DOMAIN=stats.example.com -e SUMIMI_SSL_EMAIL=you@example.com -p 443:443`，
服务端就自己去申请 Let's Encrypt 的证书 —— 不用 certbot，不用续期 cron，
第一个页面浏览之前也不用先把反向代理搭起来。

> 镜像在每个发行 tag 上发布。如果拉取被拒，或者镜像比你想要的版本旧，就自己构建 ——
> 第一次比较慢，因为 DuckDB 是从源码编的：
>
> ```bash
> docker build -t sumimi:local .
> docker run -d --name sumimi --memory 512m -p 3000:3000 -v sumimi-data:/data sumimi:local
> ```

### 或者一个文件

```bash
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ
./sumimi serve --dir ./sumimi --port 3000
```

DuckDB 编进了可执行文件：要拷的只有一个文件，旁边不用装别的。**实例目录是 `--dir`** ——
事件、账号与其余的东西都在里面。

里面那个引擎是 **DuckDB 2.0.1**，**Parquet** 与 **JSON** 已经编进去了 —— 所以冷层与
报表不需要联网。DuckDB 另外发的那些扩展（`httpfs`，用来读对象存储）是**第一次用到时
才去下载**的，而那次下载是实例唯一向互联网要的东西。

### 或者从源码

```bash
git clone https://github.com/sumimi-dev/sumimi && cd sumimi
cargo install duckdbx-cli   # 取引擎的那个工具
.x-cmd/build                 # 1 分 45 秒，不是 20 分钟
```

引擎是每个目标编一次、由 [duckdbx](https://github.com/sumimi-dev/duckdbx) 发出来的；
`.x-cmd/build` 把它取下来、按发行版说的哈希验一遍、再链上去。在本地编 DuckDB 的 C++
是**整个构建的 91%～95%** —— 11.5 到 20.8 分钟 —— 所以构建走的是取来的引擎。
整套流程在 [AGENTS.md](AGENTS.md) 里。

### 把 tracker 放到你的站上

在面板里建一个网站，把它的 id 抄下来：

```html
<script defer src="http://你的服务器:3000/sumimi.js" data-website-id="<website-id>"></script>
```

### 从 Umami 过来

```bash
sumimi migrate umami --pg postgres://user:pass@host:5432/umami
```

接口不变，所以官方的 Umami 面板与 tracker 原样就能对着 Sumimi 用。

---

## 四个存储后端，一套形状

同样的表、同样的报表、同样的数 —— 底下的引擎你自己挑。

- **DuckDB**（默认）—— 一个文件，不用跑服务，盘上最小，写路径最快。
- **ClickHouse** —— 读是痛点的时候：summary 快 5.7 倍。
- **PostgreSQL** —— 你已经在跑一个集群、不想再装一个数据库的时候。
- **SQLite** —— 你要一个别的工具也能打开的普通数据库文件的时候。

每一个数、量它的那台机器，都在博客里：[为什么是列存](https://sumimi.dev/blog/why-duckdb/)、
[为什么四条后端](https://sumimi.dev/blog/why-four-backends/)、
[小机器能扛多少流量](https://sumimi.dev/blog/how-much-traffic/)、
[为什么要离开 Umami](https://sumimi.dev/blog/leaving-umami/)。文档在
[sumimi.dev](https://sumimi.dev/)。

## 许可

**Apache-2.0** —— 见 [LICENSE](LICENSE) 与 [NOTICE](NOTICE)。

## English

[README.md](README.md) is the same thing in English.
