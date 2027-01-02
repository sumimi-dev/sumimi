---
title: macOS 15 上程序起不来？引擎包借来的系统 C++ 运行时缺一个符号
description: 在 macOS 15 上程序可能连启动都做不到，报错指向的不是你写错的那行代码。为什么起不来、修起来要花多少（408 KB），以及两条能自己查的命令。
nav: macOS 的底线
date: 2026-12-25
date_label: 2026 年 12 月 25 日
read: 约 9 分钟
lede: **在 macOS 15 上，程序可能连启动都做不到，而报错指向的并不是你写错的那行代码。**原因我们
                查到了，修法的代价也量出来了，顺带给你两条能自己查的命令。
---

- **受影响：**在 macOS 上用我们发布的 DuckDB 引擎包构建应用、并且**要发到
  macOS 15** 的下游开发者 —— macOS 15 那份运行时没有 `std::__1::__hash_memory`，macOS 26 与 27 有。
- **不受影响：**Sumimi 自身、Linux 自托管、浏览器端。Sumimi 的 macOS 产物已在
  macOS 15.7.7 上实测通过：写库、读回、查询都正常。
- **状态：**根因已确认、**修法的代价是包上 408 KB（约 3%）**、方案已定，**
  尚未进入任何发行版**；跟踪与验收清单见 [duckdbx #3](https://github.com/sumimi-dev/duckdbx/issues/3)。
- **不等发版，今天就能做的两件：**用 `bundled` 这个 feature 自己编引擎，或者用 zig
  去链 —— zig 自带的 libc++ 是静态链进去的，于是运行时就在你的二进制里。

**这一篇写给发二进制的人，不是给跑服务的人。** 你要是链我们那份预编译引擎包
，包里写的 `minos` 与它要的那个 C++ 运行时就是你的事。你要是只跑 Sumimi 自己，
macOS 产物已经验过（上面第三条），这篇对你没有用。

## 一条命令就能复现：程序起不来时长什么样

我们发布编好的 DuckDB 引擎，为的是省下编译时间：DuckDB 的 C++ 编译占整个构建的
**91% 到 95%**，16 核 Mac 上要 2 分 24 秒，CI 里每个 target 要 11.5 到 20.8
分钟。包里带着引擎归档与链接说明，下游照着说明链接即可。

拿发布版 `duckdb-2.0.1` 的 arm64 包复现（部署目标显式写成 15.0）：

```bash
pkg=duckdb-2.0.1-aarch64-apple-darwin
curl -sLO https://github.com/sumimi-dev/duckdbx/releases/download/duckdb-2.0.1/$pkg.tar.xz
tar xJf $pkg.tar.xz
clang -O2 -mmacosx-version-min=15.0 -I $pkg cprog.c $pkg/libduckdb_static.a \
  -Wl,-force_load,$pkg/libduckdb_static_extension_autoregister.a \
  -lc++ -o cprog
./cprog
```

程序没起来，dyld 说：

```text
dyld[8554]: Symbol not found: __ZNSt3__113__hash_memoryEPKvm
  Referenced from:  /private/tmp/vmchk/cprog_min15
  Expected in:      /usr/lib/libc++.1.dylib
```

两个架构表现一致：arm64 原生运行失败，x86_64 在 Rosetta 下同样失败。Rust 程序
链接同一个包时失败点更靠后 —— 该符号在这条路径上是延迟绑定，程序得以加载，随后
在首次调用时崩溃。结局相同：跑不了。

**看到 `std::__1::` 开头的 `Symbol not found`，先去看 C++ 运行时的版本，而不是回头翻自己的代码。**

## 三层原因，一个根：符号缺失、运行时借错了地方、底线失控

**三层原因，一个根：这个包动态链接宿主机的运行时，而宿主机的运行时决定它能跑
多旧的 macOS。**

### 一、引擎依赖一个 macOS 15 未提供的符号

DuckDB 以 C++ 实现。引擎归档里有 **66 处未定义引用**，全部指向 `std::__1::__hash_memory` —— C++ 标
准库的内部符号：

```bash
nm -u libduckdb_static.a | grep __hash_memory | wc -l
# 输出：66
```

arm64 与 x86_64 两个归档都是 66 处。该符号在 macOS 26 与 27 的 SDK 接口文件中
导出，macOS 15 的运行时没有。因为它是 libc++ 的内部符号，编译期不会报错，缺失
发生在运行期。

### 二、链接配置借的是宿主那一份运行时

包内 `link.txt` 只列两个归档，C++ 运行时由 crate 的 build script 补上（macOS 平台为
`cargo:rustc-link-lib=dylib=c++`），也就是**动态链接宿主机的系统运行时**。

这不是「少了一行」—— 上面那条复现命令里 `-lc++` 本来就在，照样崩。真正的问题是那份
运行时来自哪里：macOS 15 的 libc++ 里没有 `std::__1::__hash_memory`，macOS 26 与 27 的有。下游自己选
没选，最终用的都是宿主那一份。

### 三、于是这个包能跑多旧，不再由包自己决定

引擎没坏，变量在运行时。这个包的最低可用版本，实际由下游机器上的 C++ 运行时版
本决定，而不是包自己声明的 `minos 15.0`。故障表面像版本问题，实质是链接配置问题。

### 四、我们的 CI 为什么没拦住

我们的 macOS 产物在 Linux 机器上用 zig 交叉编译，zig 会静态链接自身的 libc++。
内部构建路径与下游构建路径并不相同：前者能在 macOS 15 上跑，后者不能。CI 验的
是前者。

**我们的 macOS 产物在 Linux 上用 zig 交叉编译，zig 会静态链接它自己的 libc++
—— CI 验的是下游从不走的那条路，故障是在一台 macOS 15.7.7 的机器上才出现的。包
自己写的 `minos 15.0` 不等于它真能跑的版本 —— 构建机比用户机器新，会把一整类缺陷藏起来
。**

## macOS 15 看着很老，其实它才是我们在支持的那一版

| 版本 | 代号 | 年份 | 定位 |
| --- | --- | --- | --- |
| **15** | Sequoia | 2024 | 最低支持版本。仍有大量活跃用户停留在此（行业估算约五分之一，非我方实测数据）。|
| **26** | Tahoe | 2025 | 苹果改用年份命名的第一代，带 Liquid Glass 外观。|
| **27** | Golden Gate | 2026 | 当前最新版本。|

两个细节造成了误判：

- **版本号跳号。**macOS 16 到 25 从未存在。15 与 26 实为相邻两代，数字却让它们
  看起来相隔十一代 —— 我们自己就因此差点把底线抬到 26。
- **内核另有编号。**macOS 15 对应 Darwin 24，macOS 26 对应 Darwin 25。工具打印
  出「25.5」时，那是 macOS 26 的内核版本，并不存在所谓的 macOS 25。

**我们支持 macOS 15 及更新版本；16 到 25 那几个号从来没存在过，而 macOS 15 是
Darwin 24。** 我们支持 macOS 15 及更新版本，macOS 14 及更早不在支持范围内。

## 修起来要花多少：408 KB，其他一切不变

方案是让包自带 C++ 运行时，链接说明同步改掉，不再要求下游去链宿主机的系统运行
时。

| 文件 | 字节 | xz 压缩后 |
| --- | --- | --- |
| `libc++.a` | 2,568,600 | 329,664 |
| `libc++abi.a` | 612,574 | 78,376 |
| **合计** | **3,181,174** | **408,040** |

包增加 408 KB（两个归档各自压过后的和，单条 xz 流会更小），相对 13.6 MB 的包体
积约 3%。链接后的产物体积基本不变：我们自己发的产物内部本就带一份 C++ 运行时。
运行时进二进制本身也不是体积灾难 —— 同一个源程序两种链法，Apple 链接器链出来
61,170,184 字节、zig 链出来 59,174,432 字节（两者不只差运行时，链接器与链接方
式也不同，这个差值不能全算在运行时头上）。

方案可验证：随包分发的运行时是构建工具链从 LLVM 的 libc++ 源码编出来的，那份
`libc++.a` 里确实有这个符号 —— `nm -g libc++.a | grep -c __hash_memory` 得 63。不涉及许可：苹果的 SDK 一件也没有再分发。
macOS 26 与 27 上的行为保持不变。

配套的流水线改进同步推进。**每个包的发布要过七步检查清单**：

1. `files` —— 产品要用的文件都在包里
2. `c-link` —— C 探针能链上（包说清了它要什么，那些就够了）
3. `c-run` —— C 探针能跑：写出 Parquet 文件，再读回来
4. `rust-link` —— Rust 探针能链上（产品那一侧：rustc 的链接与 C 的不是一回事）
5. `rust-run` —— Rust 探针在断网下能跑（证明可用的能力随包分发，不靠网络）
6. `archive` —— 归档是那个平台的链接器读得懂的格式
7. `size` —— 链这个包的产品没有超过体积上限

**哪台机器做得了哪一步，是机器决定的**：有目标平台工具链的机器能*链*（第 2、
4、6 步），只有目标平台那台机器能*跑*（第 3、5 步）。Linux 构建机跑不了 mac 二
进制，所以两个 macOS 包此前只完成七步中的五步。现在有 macOS 15.7 虚拟机可以跑
这两步，下一版 macOS 包将是首个完成全部七步的版本。

**包增加 408 KB —— 归档 3,181,174 B，xz 之后 408,040 B —— 相对 13.6 MB 的包体
积约 3%；链接它的产物基本不变。许可不沾，用户侧的旧系统重新可用。**

## 你的二进制中招没中招，两条命令就有答案

```bash
otool -L your-binary | grep libc++      # 有输出：借了系统的 C++ 运行时
nm -u your-binary | grep __hash_memory  # 有输出：欠了那个符号，macOS 15 上起不来
```

两条都没有输出，才说明运行时在二进制里。再看部署目标是哪个系统：

```bash
otool -l your-binary | grep -A4 -E "LC_BUILD_VERSION|LC_VERSION_MIN_MACOSX"
```

- `LC_BUILD_VERSION` 里，`minos` 是编译器部署目标，也就是你声称支持的最老 macOS；`sdk` 是编译时用的
  SDK 版本。
- 老的 Xcode 写的是 `LC_VERSION_MIN_MACOSX`，字段名不同（`version` 与 `sdk`），别把空输出当成「没问题」。

dyld 那句「built for macOS 27.3 which is newer than running OS」说的是
**minos**，不是 sdk；它只是提示，不是拒绝 —— 真正让程序起不来的，是缺失的运
行时符号。显式写了 `-mmacosx-version-min=15.0` 的二进制连这句提示都没有。

**`minos` 是部署目标，`sdk` 是编译时对着的那份；dyld 那句「built for macOS 27.3
which is newer than running OS」说的是 `minos`，它只是一句提示，不是拒绝。读完这两
个字段，在旧系统上真跑一次 —— 一台虚拟机就够，那是我们找到这个问题用的机器。
**

## 现在就用：今天有两条路，不用等

如果你的用户里有 macOS 15，两件事现在就做：查一遍你发出去的二进制在哪个系统上
就开始起不来（上面那两条命令就够），以及在你的发布流程里加一台旧系统机器。

如果你要用我们发布的 DuckDB 引擎包，今天先别在 macOS 15 上发布；但不用等：

- **自己编引擎** —— 用 `bundled` 特性，符号自然对上你机器上的 SDK：

  ```bash
  # Cargo.toml
  duckdb = { package = "duckdbx", version = "0.1", features = ["bundled"] }
  ```
- **用 zig 链接** —— zig 静态链它自己那份 libc++，运行时进二进制：

  ```bash
  cargo zigbuild --release --target aarch64-apple-darwin
  ```

  我们发出去的 macOS 产物就是这么编的，sumimi 0.22.0 在 macOS 15.7.7 上实测跑通
  。

修复进度与验收清单在 [duckdbx #3](https://github.com/sumimi-dev/duckdbx/issues/3)：下一版包会自带 C++ 运行时，并把七步检查做满。

---

**关于本文。**除两项 CI 耗时外，全部数据在底线机器上实测：引擎包取自
      `duckdb-2.0.1` 发布版，底线机器为 macOS 15.7.7 虚拟机（arm64，含 Rosetta）。
      添加 `-lc++` 的位置在
      [sumimi-dev/duckdbx](https://github.com/sumimi-dev/duckdbx) 的
      `crates/duckdbx/build.rs`；七步检查清单位于同仓库
      `scripts/harvest-duckdb.sh`；修复方案与验收清单见
      [issue 3](https://github.com/sumimi-dev/duckdbx/issues/3)。第三方名称仅作指称使用。
