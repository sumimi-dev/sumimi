# DuckDB 对 ClickHouse · 排序键 —— 2026-12-05 的原始输出

**我们在盘上输给了 ClickHouse，而原因不是引擎** —— 是**行写下去的顺序** ✓
⇒ ⇒ 这一份是那一轮的数：同一批行、同一台机器、两个引擎 ⇒ ⇒ ⇒
**同一个键，在 Parquet 里值 8.5%，在 DuckDB 自己的存储里只值 1.6%** ✓

工具在私有仓 `sumimi-pro`（`pro/examples/lose_scenario.rs` · `pro/examples/hot_order.rs`），
数据是产品的写路径写的
（`SUMIMI_PRIVACY=default` —— 记分牌那一档：地址与 agent 哈希 · vitals 关，
100 万次访问 ⇒ **2,767,665 行 · 56 列 · 三个站 · 45 天**）。

完整的讨论在 [mneme#285](https://github.com/sumimi-dev/mneme/issues/285)（要义与实验）·
[mneme#286](https://github.com/sumimi-dev/mneme/issues/286)（热库那一份）·
[D-079](https://github.com/sumimi-dev/mneme/blob/main/DECISIONS.md)（排序键的要义）✓
故事写成 blog：[mneme 的博客](https://github.com/sumimi-dev/mneme/tree/main/blog/3-storage/01-sort-key)✓

---

## 一 · 输掉的那一行（改键之前）

| | 盘上 |
|---|---:|
| **我们的 DuckDB + Parquet 冷层** | **55.7 M** |
| **我们的 ClickHouse** | **50.9 M** |

⇒ ⇒ **差在排序键**：我们的 Parquet 分片是 `ORDER BY created_at`（到达序），
ClickHouse 那张表按 `(website_id, 日, session_start, visit_id)` 排 ⇒ ⇒ ⇒
**引擎从头到尾都不是那个变量** ✓

## 二 · 改键之后（`lose-scenario.txt`）

**键改成 `(日, visit_id, event_id)`** —— 其余一个字节都没动：

| | 改之前 | 改之后 |
|---|---:|---:|
| **Parquet 分片** | 19.1 B/行 | **17.5 B/行（−8.5%）** |
| **访问成串** | 24.0% | **99.9%** |
| **我们的 DuckDB + 冷层** | 55.7 M | **50.6 M** |

**同一轮对照**（`lose-scenario.txt` 的原文）：

```
cold tier      48434220 B   (17.5 B/row)
访问成串        today 99.9%
              the new key (D-079)    17.5 B/row   (0.2% smaller)   访问成串 99.9%
              the key of clickhouse  17.5 B/row   (0.2% smaller)   访问成串 99.9%
clickhouse     79954726 B   (28.9 B/row)
duckdb + cold  50580524 B   (18.3 B/row)
```

⇒ ⇒ **ClickHouse 自己的键，用我们的写器写，也是 17.5 B/行** ⇒ ⇒ ⇒
**差从来不是格式，也不是引擎** —— **是键** ✓ ⇒ ⇒ ⇒ 而键是数据库里最便宜的一样东西 ✓

⇒ ⇒ **我们的 DuckDB + 冷层 50.6 M 对我们的 ClickHouse 80.0 M** ⇒ ⇒ ⇒ **小 1.58 倍** ✓

### 逐列（字节一行）

| 列 | 我们的分片 | ClickHouse | 我们 − CH |
|---|---:|---:|---:|
| `session_id` | 2.87 | 5.28 | **−2.41** |
| `created_at` | 3.57 | 2.28 | **+1.29** |
| `event_id` | 2.39 | 1.62 | **+0.76** |
| `page_title` | 0.30 | 1.93 | −1.64 |
| `url_path` | 0.30 | 1.52 | −1.23 |
| 五项 vitals | 各 0.00 | 各 1.00 | 各 −1.00 |
| **所有列** | **17.40** | **28.31** | **−10.91** |

⇒ ⇒ **ClickHouse 的空值映射一字节一行**（那五项 vitals 在我们的流量里是空的，它照样收）✓
⇒ ⇒ ⇒ **我们最贵的两列是时间列与事件 id** —— **那两列我们知道怎么变便宜，还没做** ✓

## 三 · 没料到的那一半：同一个键，DuckDB 自己的存储只值 1.6%

`hot-order.txt`（三个文件互为对照 —— 同一批行、同一个引擎、同样的写法）：

| | B/行 | 访问成串 | 块（256 KB） |
|---|---:|---:|---:|
| **今天的热库**（Appender · 每批 5,000 行） | 43.4 | 24.0% | 453（**114 空 · 25%**） |
| **同一批行 · 一次写完**（不排序） | 30.5 | 24.0% | 322（0 空） |
| **同一批行 · 一次写完 · D-079 的形状** | **30.0** | **99.9%** | 317（0 空） |

⇒ ⇒ **排序完全照做了**（访问成串 24.0% 变 99.9%）⇒ ⇒ ⇒ **文件只小了 1.6%** ✓
⇒ ⇒ ⇒ 原因：**DuckDB 逐列按行组压，字典与位打包不看邻接**（只有游程那一类吃邻接）⇒ ⇒ ⇒
**「把表排一下」基本上是一条 Parquet 的教训** ✓

### 死块：文件比里面的行大

```
today            453 blocks   used   339   free   114 (25%)
plain            322 blocks   used   322   free     0 (0%)
D-079's shape    317 blocks   used   317   free     0 (0%)
```

⇒ ⇒ **DuckDB 把块放出来了，却不还给文件系统**（`VACUUM` 也不会让文件变小）⇒ ⇒ ⇒
**只有重写能把那部分要回来** ⇒ ⇒ ⇒ 在我们的热库上，那值 **30%** ✓

### 批的大小不是那把钥匙

| 一批 | 字节 | B/行 | 空的块 |
|---|---:|---:|---:|
| 5,000 | 119,586,816 | 43.2 | 25% |
| 20,000 | 119,062,528 | 43.0 | 27% |
| 100,000 | 113,557,504 | 41.0 | 26% |
| **一次写完** | 83,935,232 | **30.3** | **0%** |

⇒ ⇒ **批放大二十倍，死块一点没动** ⇒ ⇒ ⇒ **只有重写能清掉它** ✓

## 四 · 怎么复现

```bash
# 私有仓：记分牌那一档（default）
SUMIMI_PRIVACY=default cargo run --release --example lose_scenario -p sumimi-pro -- 1000000
SUMIMI_PRIVACY=default cargo run --release --example hot_order -p sumimi-pro -- 1000000
```

**引擎**：DuckDB 2.0.1（crate `duckdb 1.20001.0`）· ClickHouse 26.12（`lose-scenario` 那一个）·
macOS / arm64 ✓

**这些数的边界**：是我们的负载（2,767,665 行 · 56 列 · 三个站）⇒ ⇒ Parquet 那一侧用 ZSTD，
DuckDB 那一侧用引擎自己的逐列选择 ⇒ ⇒ ⇒ **哪一步把块放出来的没有查清**（Appender 的行组
处理，还是 WAL 的 checkpoint）⇒ ⇒ ⇒ 只知道**重写能要回来、批放大要不回来** ✓
