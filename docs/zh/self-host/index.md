---
title: 自托管
description: 在 1 vCPU / 512 MB 的机器上完整部署：不需要 root 也不需要 systemd 的自恢复服务、服务器自己拿到的证书，以及真的能还原的备份。
og_description: 在 1 vCPU / 512 MB 的机器上完整部署：不需要 root 也不需要 systemd 的自恢复服务、服务器自己拿到的证书，以及真的能还原的备份。
og_type: article
json_type: TechArticle
json_name: Sumimi 数咪咪
section: 文档
date: 
lede: 在一台 1 vCPU / 512 MB 的机器上完整部署：不需要 root 也不需要 systemd 的自恢复服务、
              服务器自己给自己拿的证书，以及真的能还原的备份。
              服务器是单个自包含的可执行文件 —— DuckDB 已经编进去了 ——
              所以部署它就是把这一个文件拷到机器上。
heading: 在便宜的 VPS 上自托管
nav: 自托管
article: docs-body
---

## 这台机器需要什么

| 资源 | 数量 | 说明 |
| --- | --- | --- |
| vCPU | 1 | 够用。两次刷盘之间服务器是闲着的。 |
| RAM | 512 MB | DuckDB 默认卡在 256 MB，这样 OOM killer 就不会来。 |
| 磁盘 | 10 GB | 数据库很小；一次浏览也就几十个字节。 |
| 操作系统 | Debian 13 / Ubuntu 24.04+ | 任何 Linux 都行。Alpine 需要 `libstdc++` 和 `libgcc`。 |
| 程序 | 一个可执行文件 | `sumimi` —— 服务器和分析用的 CLI 在同一个程序里。自包含：DuckDB 已经编进去了。 |

是 DuckDB 的内存上限让 512 MB 这件事可行。默认是机器内存的一半；你想心里有底就
显式设它：

```
SUMIMI_DUCKDB_MEMORY_LIMIT=256MB
```

这个也要设 —— 它不是 Sumimi 的设置，而它比其它所有设置加起来都值钱：

```
MALLOC_MMAP_THRESHOLD_=65536
```

glibc 会把释放掉的大块的页留着，不还给操作系统，于是峰值再也降不下来。这一条是
让它把超过 64 KB 的东西单独映射，块一释放页就还回去：在同一台服务器、同一速率
下实测，**峰值降 −12% 到 −21%**。代价是每个大块一次系统调用，大约是吞吐的 5%
—— 它是一个旋钮，不是白捡的便宜。[容器镜像](../install/#1-docker--the-default) 已经替你设好了。它是 glibc 的设置，所以在
macOS 上不起作用。

小机器上还值得知道的其它旋钮：

- `SUMIMI_MAX_QUEUE`（默认 `100000`）—— 内存里最多缓冲多少个事件，超了就从最旧的开始丢。过载时服务器
  丢数据而不是死掉；计数器在 `/api/heartbeat` 里能看到。
- `SUMIMI_FLUSH_INTERVAL_SECS`（默认 `2`）—— 写线程多久提交一批。两秒能把磁盘 I/O 压低，面板最多也就滞后
  这么久。
- `SUMIMI_MAX_BATCH`（默认 `1000`）—— 一次写最多装多少个事件。这一批就是写路径在内存上的开销，所以
  也是写线程故意攥在手里的东西。

## 方案 A：容器

机器上有 Docker 的话，这是最短的路：一个容器、一个卷，Docker 会在它死掉时把它
拉起来。[安装指南](../install/#1-docker--the-default) 里有那条命令。

```
docker run -d --name sumimi \
  --restart unless-stopped \
  -p 3000:3000 -p 443:443 \
  -v sumimi-data:/data \
  -e SUMIMI_SSL_DOMAIN=stats.example.com \
  -e SUMIMI_SSL_EMAIL=you@example.com \
  ghcr.io/sumimi-dev/sumimi:latest
```

这一页剩下的部分，是给那些不想跑容器的人：一个可执行文件加一个目录。

## 方案 B：一个可执行文件，当成服务跑

没有容器运行时的时候，这是默认做法。`sumimi service start` 会用一个**监管进程**（supervisor）跑
服务器 —— 那是第二个进程，它看管服务器并在它死掉时把它拉起来。没有 systemd，没
有 init 脚本，不需要 root：所有东西都待在实例目录里，所以它就以装它的那个用户
的身份跑。

### 1. 建用户和目录

用一个专门的无特权用户跑服务器。它从来不需要 root，也从来不需要往数据目录以外
的地方写。

```
sudo useradd --system --home /var/lib/sumimi --shell /usr/sbin/nologin sumimi
sudo mkdir -p /var/lib/sumimi
sudo chown sumimi:sumimi /var/lib/sumimi
sudo chmod 0750 /var/lib/sumimi
```

也可以不建专用用户，直接用你自己跑 —— 同样行，下面那些命令的 `--dir ~/sumimi` 写法就是这种
情况。

### 2. 装可执行文件

```
# download and unpack the release archive
cd /tmp
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ

# install the one executable — that is all there is to do
sudo install -m 0755 sumimi /usr/local/bin/

# the js/ and docs/ directories from the archive (see below)
sudo install -d -m 0755 /opt/sumimi
sudo cp -r js docs /opt/sumimi/
```

> 一个文件，没什么要配的
>
> DuckDB 已经编进可执行文件，所以 `sumimi` 是完全自包含的：没有 `libduckdb.so`
> 要装，没有 `LD_LIBRARY_PATH` 要设，也没有 `ldconfig` 要跑。把一个文件拷到机器
> 上就能跑。
>
> 发行包里还带着 `sumimi-server` 和 `sumimi-client` 两个软链，指回 `sumimi`，给
> 喜欢用明确名字的人 —— 它们是同一个文件。

发行包里还有两个目录：`docs/`，服务器在 `/docs` 上把它当成本文档站发出去；`js/`，装的是
面板前端。只有当你要用 `SUMIMI_APP_URL=/app` 自己从后端发前端时才需要 `js/` —— 默认前端走 CDN。采
集器已经编进二进制，所以不管你拷不拷那个目录，`/sumimi.js` 都能用。

### 3. 启动

一条命令，带上证书要签发的域名：

```
sudo -u sumimi sumimi service start \
  --dir /var/lib/sumimi \
  --domain stats.example.com \
  --email you@example.com
```

之后用四条命令管这个服务：

```
sumimi service status --dir /var/lib/sumimi
sumimi service restart --dir /var/lib/sumimi
sumimi service stop --dir /var/lib/sumimi
```

| 命令 | 做什么 |
| --- | --- |
| `start` | 启动监管进程，监管进程再启动服务器。它拒绝启动第二次。 |
| `status` | 在不在跑、跑了多久、重启过几次、日志在哪儿。 |
| `stop` | 让服务器优雅地停下来 —— 写线程把数据刷出去，实例存储做 checkpoint —— 然后等它结束。 |
| `restart` | 停掉再起来，参数不变。 |

服务器的输出写到 `/var/lib/sumimi/service/log`，所以对它 `tail -f` 就是看日志：

```
tail -f /var/lib/sumimi/service/log
```

### 4. 它死掉的时候会发生什么

监管进程盯着服务器。服务器一旦退出 —— OOM killer、段错误、没被处理的错误 —— 监
管进程就按退避策略起一个新的：一秒，然后两秒，然后四秒，最多退到三十秒。如果服
务器连着五次死掉、每次都没活过十秒，监管进程就放弃并明说，而不是把一个坏掉的东
西永远重启下去。

> 两个进程，是故意的
>
> 同一个进程里头的监管进程是没有用的：被内核杀掉的进程已经没了，它里面的任何东西
> 都拉不回来。所以服务器是一个小监管进程的子进程，而监管进程是另一个能活过它的可
> 执行文件。

状态就在实例目录里，所以 `status` 不需要任何特权就能用：

```
/var/lib/sumimi/
├── data.duckdb          the sites and the bookkeeping
├── data.sites/          the events — one file per site
│   └── s_<site>.duckdb
├── instance.sqlite      the accounts, the log, the imports, the cache
├── acme/                the TLS certificate cache
├── jwt-secret           the signing secret
└── service/
    ├── status.json       the state, rewritten every heartbeat
    ├── log               the server's output
    └── stop              the stop request
```

## TLS —— 证书

在便宜的 VPS 上，通常最耗时间的就是这一块，所以 Sumimi 自己来办。有两种办法，
二选一。

### 方案 A：让 Sumimi 自己管 TLS（默认） {#lets-sumimi-manage-tls-itself}

有域名的话，服务器通过 ACME 向 **Let's Encrypt** 要一张证书，并在后台续期。
没有 certbot，没有续期的 cron 任务，也没有一个专职做 TLS 的反向代理 —— 挑战方
式是 TLS-ALPN-01，所以 443 端口必须直接通到 Sumimi 进程。

```
# as a service (what the start command above does)
sumimi service start --dir /var/lib/sumimi \
  --domain stats.example.com --email you@example.com

# or in the foreground
sumimi serve --dir /var/lib/sumimi \
  --ssl stats.example.com --ssl-email you@example.com
```

有两件事必须成立：域名要指到这台主机，443 端口要能通到进程。DNS 记录还没生效是
首次签发失败最常见的原因 —— 用 `dig +short stats.example.com` 查一下。

证书缓存在实例目录里的 `acme/` —— 备份的时候把它一起带上，否则服务器得重新去要一张
。

### 方案 B：前面放一个反向代理 {#option-b-a-reverse-proxy-in-front}

如果机器上已经有别的东西占着 443 端口，或者你出于别的原因想要一个代理，那就在
前面放一个。服务器绑在 `127.0.0.1` 上，所以外网直接碰不到它；代理负责终结 TLS，再转发
明文 HTTP。

下面的配置转发到 **3999** 端口，所以服务器要起在那个端口上 —— 默认是 3000，
而代理指错端口正是这个方案唯一会踩的坑：

```
sumimi service stop --dir /var/lib/sumimi
sumimi service start --dir /var/lib/sumimi --port 3999
```

#### Caddy

Caddy 自己就能拿到并续期 Let's Encrypt 的证书 —— 不用 cron，不用 certbot。这是
最短的正确配置。

```
sudo tee /etc/caddy/Caddyfile >/dev/null <<'EOF'
stats.example.com {
    encode zstd gzip
    reverse_proxy 127.0.0.1:3999
}
EOF
sudo systemctl reload caddy
```

#### nginx

```
sudo tee /etc/nginx/sites-available/sumimi >/dev/null <<'EOF'
server {
    listen 80;
    listen [::]:80;
    server_name stats.example.com;
    return 301 https://$host$request_uri;
}
server {
    listen 443 ssl http2;
    listen [::]:443 ssl http2;
    server_name stats.example.com;
    ssl_certificate     /etc/letsencrypt/live/stats.example.com/fullchain.pem;
    ssl_certificate_key /etc/letsencrypt/live/stats.example.com/privkey.pem;
    add_header Strict-Transport-Security "max-age=31536000" always;
    add_header X-Content-Type-Options "nosniff" always;
    add_header Referrer-Policy "no-referrer" always;
    location / {
        proxy_pass http://127.0.0.1:3999;
        proxy_http_version 1.1;
        proxy_set_header Host              $host;
        proxy_set_header X-Real-IP         $remote_addr;
        proxy_set_header X-Forwarded-For   $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }
    # the tracker is a static file; let it cache briefly
    location = /sumimi.js {
        proxy_pass http://127.0.0.1:3999;
        proxy_set_header Host $host;
        add_header Cache-Control "public, max-age=300";
    }
}
EOF
sudo ln -sf /etc/nginx/sites-available/sumimi /etc/nginx/sites-enabled/
sudo nginx -t && sudo systemctl reload nginx
```

用 nginx 的话，证书拿 certbot 去要：

```
sudo certbot --nginx -d stats.example.com
```

certbot 会装一个定时器，每天续两次证书并重载 nginx。

#### ACME 的一般情况

两种办法的证书都来自 Let's Encrypt 的 ACME，续期都是自动的。它要工作需要两件事
：80 端口必须能从外网通到，而且域名已经指向你服务器的 IP 地址。

80 端口关着的话，就改用 DNS-01 挑战（certbot 配 DNS 插件，或者 `acme.sh --dns`）。这跟任何
一家 DNS 服务商都配得上，而且不需要任何入站端口。Sumimi 自己那张证书用的是
TLS-ALPN-01，它需要 443 端口。

## 防火墙

只有代理需要能被访问。其余的都关着。

```
sudo ufw allow OpenSSH
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
sudo ufw enable
sudo ufw status
```

3000 端口（或者 3999）是故意不开的：有了反向代理，服务器绑在回环地址上，只能通
过代理访问。

如果你让 Sumimi 自己管 TLS，443 端口就要直接通到 Sumimi 进程，所以把服务器绑到
一个公网地址上，并把端口打开：

```
# the service binds to every address by default; if you bound it
# to loopback, change that
sumimi service stop --dir /var/lib/sumimi
sumimi service start --dir /var/lib/sumimi \
  --domain stats.example.com --email you@example.com --host 0.0.0.0
```

80 端口可以一直关着 —— Sumimi 用的 ACME 挑战跑在 443 端口上。

## 备份

一个实例就是一个**目录**，所以备份就是把一个目录拷一份。里面装着站点（`data.duckdb`）
、事件（`data.sites/` —— 每个站一个文件）、账号、日志和缓存（`instance.sqlite`）、签名密钥（`jwt-secret`）、以
及 TLS 缓存。先把服务停掉，拷贝才是一致的 —— DuckDB 有预写日志，活着的时候拷可
能拷不全。没有库需要备份：可执行文件都是自包含的，所以只要拷实例目录。

```
# a nightly snapshot
sudo tee /usr/local/bin/sumimi-backup >/dev/null <<'EOF'
#!/bin/sh
set -eu
DEST=/var/backups/sumimi
STAMP=$(date -u +%Y%m%dT%H%M%SZ)
mkdir -p "$DEST"
sumimi service stop --dir /var/lib/sumimi
# the sites, the events (one file per site), the accounts and the secret
cp -a /var/lib/sumimi/data.duckdb "$DEST/data-$STAMP.duckdb"
cp -a /var/lib/sumimi/data.sites "$DEST/sites-$STAMP"
cp -a /var/lib/sumimi/instance.sqlite "$DEST/instance-$STAMP.sqlite"
# the write-ahead log, if the server was killed instead of stopped —
# it holds whatever was written since the last checkpoint
cp -a /var/lib/sumimi/instance.sqlite-wal "$DEST/" 2>/dev/null || true
cp -a /var/lib/sumimi/jwt-secret "$DEST/" 2>/dev/null || true
# the ACME account and certificates, if Sumimi manages TLS itself
cp -a /var/lib/sumimi/acme "$DEST/" 2>/dev/null || true
sumimi service start --dir /var/lib/sumimi
find "$DEST" -name 'data-*.duckdb' -mtime +30 -delete
find "$DEST" -name 'sites-*' -mtime +30 -exec rm -rf {} +
EOF
sudo chmod 0755 /usr/local/bin/sumimi-backup
```

```
sudo tee /etc/cron.d/sumimi-backup >/dev/null <<'EOF'
30 3 * * * root /usr/local/bin/sumimi-backup
EOF
sudo chmod 0644 /etc/cron.d/sumimi-backup
```

副本也留着机器之外 —— 用 `rsync` 同步到另一台机器，或者用 `restic` 存到你自己掌握的对象
存储里。跟机器同在一块盘上的备份不算备份。

### 还原

```
sumimi service stop --dir /var/lib/sumimi
cp -a /var/backups/sumimi/data-20260115T033000Z.duckdb /var/lib/sumimi/data.duckdb
rm -rf /var/lib/sumimi/data.sites
cp -a /var/backups/sumimi/sites-20260115T033000Z /var/lib/sumimi/data.sites
cp -a /var/backups/sumimi/instance-20260115T033000Z.sqlite /var/lib/sumimi/instance.sqlite
chown -R sumimi:sumimi /var/lib/sumimi/data.duckdb /var/lib/sumimi/data.sites /var/lib/sumimi/instance.sqlite
sumimi service start --dir /var/lib/sumimi
curl -s http://127.0.0.1:$SUMIMI_PORT/api/heartbeat
```

## 方案 C：交给 systemd 管

有些机器交给系统管更省事。一个 systemd 单元把日志放在 `journalctl` 里，把重启策略也放在
一处。服务器不在乎你选哪一个。

### 环境文件

密钥不该待在单元文件里，也不该待在仓库里。把它们放进一个只有服务用户能读的文件
。

```
sudo install -d -m 0750 /etc/sumimi
sudo tee /etc/sumimi/sumimi.env >/dev/null <<'EOF'
# the instance directory: the events, the accounts, the logs, the secret
SUMIMI_DIR=/var/lib/sumimi
SUMIMI_HOST=127.0.0.1
SUMIMI_PORT=3999

# a long random string; mint one with: openssl rand -hex 32
SUMIMI_JWT_SECRET=replace-me-with-64-hex-characters

SUMIMI_ADMIN_USER=admin
SUMIMI_ADMIN_PASSWORD=replace-me-with-a-long-passphrase

# keep events for a year, then prune
SUMIMI_RETENTION_DAYS=365

# stay inside a 512 MB box — the default is half of the machine's memory
SUMIMI_DUCKDB_MEMORY_LIMIT=256MB
SUMIMI_MAX_QUEUE=100000
SUMIMI_FLUSH_INTERVAL_SECS=2

# give the pages of a large block back to the OS instead of keeping them:
# -12% to -21% of the peak, for about 5% of the throughput (Linux only)
MALLOC_MMAP_THRESHOLD_=65536

# directory holding the dashboard frontend and this docs site
SUMIMI_JS_DIR=/opt/sumimi/js
SUMIMI_DOCS_DIR=/opt/sumimi/docs

# the dashboard frontend comes from a CDN by default; uncomment this to
# serve it from the backend's own js/ directory instead (air-gapped installs)
# SUMIMI_APP_URL=/app

# let Sumimi manage TLS itself (see the TLS section above)
# SUMIMI_SSL_DOMAIN=stats.example.com
# SUMIMI_SSL_EMAIL=you@example.com
EOF

sudo chown root:sumimi /etc/sumimi/sumimi.env
sudo chmod 0640 /etc/sumimi/sumimi.env
```

你要是不设 `SUMIMI_JWT_SECRET`，服务器第一次跑的时候会自己生成一个随机密钥，写进实例目录（`/var/lib/sumimi/jwt-secret`
，权限 `0600`）。这也没问题，但显式设了的话，换机器时这个密钥能跟着过去。

### 单元文件

```
sudo tee /etc/systemd/system/sumimi.service >/dev/null <<'EOF'
[Unit]
Description=Sumimi web analytics
Documentation=https://sumimi.dev/docs/
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=sumimi
Group=sumimi
EnvironmentFile=/etc/sumimi/sumimi.env
ExecStart=/usr/local/bin/sumimi serve
Restart=on-failure
RestartSec=5

# hardening: the service only ever needs to write its own data directory
NoNewPrivileges=yes
PrivateTmp=yes
PrivateDevices=yes
ProtectSystem=strict
ProtectHome=yes
ProtectKernelTunables=yes
ProtectKernelModules=yes
ProtectControlGroups=yes
RestrictAddressFamilies=AF_INET AF_INET6 AF_UNIX
RestrictNamespaces=yes
LockPersonality=yes
ReadWritePaths=/var/lib/sumimi

[Install]
WantedBy=multi-user.target
EOF

sudo systemctl daemon-reload
sudo systemctl enable --now sumimi
sudo systemctl status sumimi
```

命令行里故意一个参数都没有：所有配置都来自环境文件，所以 `sudo systemctl edit sumimi` 就够在跑着的机器
上改一个设置了。

```
sudo journalctl -u sumimi -f
```

第一次启动时服务器会建管理员用户。如果 `SUMIMI_ADMIN_PASSWORD` 没设，生成的密码会在日志里打印一次
，而且只有那一次：

```
[sumimi] created the admin user 'admin'
[sumimi] password: 8f3c1b9d0e7a4f26b5c8d1e3a9f7b2c4
[sumimi] store it now — it is not shown again
```

## 升级

换掉可执行文件，重启。数据库的 schema 是只增不改的 —— 新版本打开旧数据库不需要
迁移步骤 —— 数据也还在原地。

```
# download the new release
cd /tmp
curl -fsSL https://github.com/sumimi-dev/sumimi/releases/latest/download/sumimi-linux-amd64.tar.xz | tar xJ

# stop, replace, start
sumimi service stop --dir /var/lib/sumimi
sudo install -m 0755 sumimi /usr/local/bin/
sumimi service start --dir /var/lib/sumimi
```

先备份 —— 这不花钱，而且它是唯一一件你弄不回来的事。

Sumimi / 数咪咪是一个独立的开源项目，是 Umami 的开源替代品，并实现了 Umami v2
的 HTTP API。以 Apache-2.0 授权。

---

Sumimi / 数咪咪是一个独立的开源项目，是 Umami 的开源替代品，
      并实现了 Umami v2 的 HTTP API。以 Apache-2.0 授权。
