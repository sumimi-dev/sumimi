---
title: Debian 11 上程序起不来？那份预编译引擎在更新的 glibc 上编过，缺符号
description: 我们的 Linux 二进制要 glibc 2.38，于是 Debian 11 与 Ubuntu 22.04 都拒绝启动它们 —— 容器不受影响。三条命令，判断你自己的二进制有没有事。
nav: Linux 的底线
date: 2027-01-01
date_label: 2027 年 1 月 1 日
read: 约 9 分钟
lede: **在 Debian 11 上，一个程序可以在还没开始跑之前就失败，而报错指的是一个符号，不是你写错的那
                一行。**下面说清原因、量出底线，并给你三条命令，判断你自己的二进制有没有这个问题。
---

- **谁会受影响：**下载我们的 Linux 二进制（`x86_64` 或 `aarch64`）、或者链我们那份预编译
  引擎包，跑在 C 库比 **glibc 2.38** 老、或者 C++ 运行时比
  **GLIBCXX_3.4.30** 老的机器上 —— 也就是 Debian 11 与 12、Ubuntu 18.04 /
  20.04 / 22.04、RHEL 8 与 9、CentOS 7。**Alpine 是另一种失败**：那边根本没有
  glibc，缺的是加载器，报错是「not found」，不是一个版本号。
- **谁不受影响：**容器镜像、macOS 与 Windows 的构建，以及 2024 年之后的 Linux
  机器 —— Ubuntu 24.04、Debian 13、Fedora 39 及更新。
- **当前状态：**原因已确认，底线已量出，**修法已定：老机器走容器**。底线写进
  了 [安装页](/zh/install/)；另外两条路是什么、各要多少钱，在下面。
- **那三条命令：**`objdump -T ./your-binary` 跑两遍 —— 一遍看 `GLIBC_`，一遍看 `GLIBCXX_` 与 `CXXABI_` —— 再 `ldd --version | head -1` 看这台
  机器有什么。完整写法在下面那一节。

**这一篇写给下游** —— 下载我们那份 Linux 二进制、或者链我们预编译引擎包的人
。你自己搭 PostgreSQL 跑分析的话，这篇与你无关。

## 一条命令复现：跑不起来的程序长什么样

我们发布编好的 DuckDB 引擎，是为了省编译时间：C++ 那一部分是**整个构建的
91–95%**。16 核 Mac 上 2 分 24 秒，CI 里每个目标 11.5 到 20.8 分钟。包里带着
引擎的归档与链接说明，下游照着链就行。

把我们发的 Linux 构建拿到一台 Debian 11 上跑。**先装两个包** —— 干净的
Debian 11 既没有解压的工具，也没有读二进制的工具：

```bash
apt-get install -y xz-utils binutils
version=sumimi-v0.25.0-Linux-x86_64
curl -sLO https://github.com/sumimi-dev/sumimi/releases/download/v0.25.0/$version.tar.xz
tar xJf $version.tar.xz && ./sumimi --version
```

它没起来。加载器说：

```text
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `GLIBCXX_3.4.29' not found (required by ./sumimi)
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `GLIBCXX_3.4.30' not found (required by ./sumimi)
./sumimi: /usr/lib/x86_64-linux-gnu/libstdc++.so.6: version `CXXABI_1.3.13' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.32' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by ./sumimi)
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: weak version `GLIBC_2.39' not found (required by ./sumimi)
```

在 Debian 12（glibc 2.36）上，C++ 那几行没了，剩下的是一行：

```text
./sumimi: /lib/x86_64-linux-gnu/libc.so.6: version `GLIBC_2.38' not found (required by ./sumimi)
```

**这里头没有你的代码什么事。**程序连第一条指令都没走到：动态加载器找不到它被
链上的那几个符号。两个架构的表现一样，`aarch64` 那份要的是同样那几个库的同样几个版本
。

**加载器在第一条指令之前就拒绝了：`objdump -T` 给出二进制要的 glibc 版本，在你支持的最
老那台机器上做同样的检查就是全部的测试。先看它是在什么系统上链的，别先看你的代
码。**

## 两条底线：C 运行时与 C++ 运行时

报错里有两个库，它们有两条不同的底线。问二进制自己就是全部的检查 —— 一条命令，
不靠猜：

```bash
objdump -T ./sumimi | grep ' DF ' | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1
objdump -T ./sumimi | grep -oE 'GLIBCXX_[0-9.]+|CXXABI_[0-9.]+' | sort -u -V | tail -3
```

我们的 Linux 二进制答：

```text
GLIBC_2.38
GLIBCXX_3.4.30
CXXABI_1.3.13
```

| 库 | 是什么 | 我们要的 | Debian 11 有 | Debian 12 有 |
| --- | --- | --- | --- | --- |
| `libc` | C 运行时 —— 每个程序都链它 | **glibc 2.38**（还有 2.39 是弱的）| 2.31 | 2.36 |
| `libstdc++` | C++ 运行时 —— DuckDB 是 C++ 写的 | **GLIBCXX_3.4.30**（GCC 12）与 CXXABI_1.3.13 | GLIBCXX_3.4.28（GCC 9）| GLIBCXX_3.4.30（GCC 12）|

**真正的底线是一对，不是一个数：glibc 2.38 或更新，且 C++ 运行时来自 GCC 12
或更新。**也就是说 2023 年发布的 Debian 12 都不够格，Debian 13（2025）与
Ubuntu 24.04（2024）够。

**Debian 12 是 2023 年发布的，glibc 是 2.36 而二进制要 2.38，所以仍然不够格；
它的 C++ 运行时（GLIBCXX_3.4.30）已经够格，Debian 13（2025）与 Ubuntu 24.04（
2024）也够。**

## 为什么：链接的那个引擎是在更新的系统上编的

预编译的引擎是在 CI 的机器上编的，而那些机器比人们跑服务器的机器新。把一个静态
归档链进程序，你就把它的要求一并继承过来 —— 跟你继承一个头文件的版本要求一样。

这个症状在致命之前是看不见的：`ldd` 在库都够的机器上看不出什么不对，构建过了，测
试过了，二进制传上去了。这个要求只在缺符号的机器上显形，在那里它不是警告，是加
载器拒绝启动。

同一个机制在树的另一边也咬过我们，写在 [macOS 底线](/zh/blog/the-macos-floor/) 那篇里：macOS 上引擎动态链接宿主机
的 C++ 运行时，而 macOS 15 那份没有引擎要的符号。那边的修法是把运行时带进二进
制里。**Linux 上的对应做法是：在你要支持的最老的系统上编译那个引擎** —— 就是
下面的 B。

## 容器不受影响

容器镜像**在镜像里**编那个引擎，用的是 Debian bookworm，所以镜像里那个二进制
只要求 glibc 2.34（bookworm 自己提供 2.36），一个 `__isoc23_*` 符号也没有：

```bash
docker create --name sumimi ghcr.io/sumimi-dev/sumimi:0.25.0
docker cp sumimi:/app/sumimi ./sumimi-in-image
objdump -T ./sumimi-in-image | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1
# GLIBC_2.34
```

而容器不在乎宿主有多老：它自带 C 库，自带 C++ 运行时。**跑在 Debian 11 宿主上
的容器，跑的是同一个在 Debian 11 上拒绝启动的二进制。**

这就是那些我们够不着的机器的答案：**容器是便携的那一种，单文件是快的那一种。
** 我们也试过让镜像也用那份预编译的引擎 —— 镜像的构建能从 25 分钟降到 3 分钟
—— 而它链不上，原因正是这篇文章讲的：那份预编译要 glibc 2.38，而镜像的基础镜像
是 2.36。

## 我们选的那条路，以及另外两条的代价

底线是「我们支持谁」的决定，不只是技术问题。我们选了 **A**：底线写进文档，老
机器走容器 —— 它零成本，而容器每个发布都过一遍检查（拉、起、登录、建站、发一条
事件、问出数字）。

| 路 | 做什么 | 代价 |
| --- | --- | --- |
| **A · 把底线写进文档** | 安装页里写明：Linux 二进制要 glibc 2.38 与 GCC 12 的 C++ 运行时。老机器用容器。| 不用做任何东西。老机器需要 Docker。|
| **B · Linux 构建也自己编引擎** | 像容器那样，在最老支持的基础镜像上编 amalgamation。底线随那个基础镜像走。| 每个 Linux 目标的构建多约 20 分钟，而且构建要备着那个最老的基础镜像。|
| **C · 层 0 再发一份给老 glibc 的引擎** | 层 0 在老基础镜像上再编一份发出来，Linux 构建链那一份。| 层 0 的工作量，以及一份要一直维护的包。|

**B 与 C 其实是同一件事**：底线由引擎编译时所在的系统决定，别的都动不了它 ——
它们只是把成本放在不同的地方。**B** 是每个 Linux 目标每次发布多约 20 分钟；
**C** 是层 0 的工作量，加上一份要一直维护的包。要不要付这两笔钱，看老机器对
**单文件**有没有硬需求：现在没有，所以先不付。

## 三条命令判断你的二进制有没有事

在发布一个链了预编译引擎的二进制之前，先问它要什么 —— 在将要跑它的那台机器上，
以及在你支持的最老那台上：

```bash
# 二进制要什么（只算硬要求）
objdump -T ./your-binary | grep ' DF ' | grep -oE 'GLIBC_[0-9]+\.[0-9]+' | sort -u -V | tail -1

# 它要的 C++ 运行时
objdump -T ./your-binary | grep -oE 'GLIBCXX_[0-9.]+|CXXABI_[0-9.]+' | sort -u -V | tail -3

# 这台机器有什么
ldd --version | head -1
```

第一个数跟最后一个数比：二进制要的**硬** glibc 这台机器没有，它在这里就起不
来。`grep ' DF '` 是关键 —— 弱引用（清单里的 `w`）是偏好不是要求，而一个二进制两种都带。

C++ 运行时是第二条底线，有它自己的版本号：一台机器可以有 glibc 2.38，却缺 `GLIBCXX_3.4.30`
。这一条大家会忘。

同样的检查，在目标机器上是 `readelf --version-info ./your-binary | grep GLIBC_ | sort -V | tail -1`；C++ 运行时那条是 `strings ./your-binary | grep -oE 'GLIBCXX_[0-9.]+|CXXABI_[0-9.]+' | sort -V | tail -1`。

**两条底线要一起看：一条是 `objdump -T` 查硬性 glibc 要求（`GLIBC_2.38`），另一条是 C++ 运行时
（`GLIBCXX_3.4.30`、`CXXABI_1.3.13`）；一台机器可能有其中一条而缺另一条，只查 glibc 是不够的。**

## 现在就能做：两条路，都不用等

如果你在跑服务器的机器比较老，今天有两个动作，两个都不用等我们：

- **跑容器** —— 它自带 C 库与 C++ 运行时，宿主多老就不重要了：

  ```bash
  docker run -d --name sumimi \
    --restart unless-stopped \
    -p 3000:3000 -p 443:443 \
    -v sumimi-data:/data \
    ghcr.io/sumimi-dev/sumimi:latest
  ```

  同一个标签下有 `linux/amd64` 与 `linux/arm64` 两个架构，而且每次发布都要过一遍检查：拉下来、起起来
  、登录、建站、发一条事件、问出数字。管理员密码打在容器的日志里 —— `docker logs sumimi` —— 因为
  新装的实例总得有一个。
- **在那台机器上从源码编** —— 默认的构建会在你编的地方编那个引擎，于是二进制继
  承的是*你的*系统的库：

  ```bash
  git clone https://github.com/sumimi-dev/sumimi
  cd sumimi && cargo build --release
  # 二进制在 target/release/sumimi
  ```

  在小机器上大约二十分钟 —— C++ 那个引擎是整个构建的 91–95% —— 而结果能跑在那台
  机器上，也能跑在比它更老的机器上。

  如果你是在写自己的程序、用我们的引擎而不是跑我们这个产品，那么同一条底线是一个
  feature：`duckdb = { package = "duckdbx", version = "0.1", features = ["bundled"] }`

如果你还是要用那份预编译的引擎：**在你支持的最老的系统上构建**，不是在你手边
最新的那台上。这个要求是由引擎在哪台机器上编出来的决定的，在新机器上测多久都测
不出来。

---

**关于这篇。**文里每个数都是在 v0.25.0 发布的产物与镜像上量的：Linux 二进制从发布页下载，
失败在 Debian 11（glibc 2.31）与 Debian 12（glibc 2.36）的容器里复现，而要求是用
`objdump -T` 从二进制里读出来的。跟踪在
[mneme #531](https://github.com/sumimi-dev/mneme/issues/531)；引擎包在
[sumimi-dev/duckdbx](https://github.com/sumimi-dev/duckdbx)；macOS 那一段是
[macOS 底线](/zh/blog/the-macos-floor/)。第三方的名字只是提及。
