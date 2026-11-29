# Parquet 那一层（冷层）—— 2026-11-29 的原始输出

工具在私有仓 `sumimi-pro`（`pro/examples/duck_parquet.rs` · `duck_parquet_read.rs` ·
`duck_shards.rs` · `duck_footer_cache.rs` · `duck_archive.rs`），数据是产品的写路径写的
（`SUMIMI_PRIVACY=aligned`，100 万次访问 ⇒ **2,767,665 行 = 999,890 次访问 ·
2,439,233 个页面浏览**）。

完整的讨论与待拍项在 [mneme#211](https://github.com/sumimi-dev/mneme/issues/211)。

## 一 · Parquet 对 DuckDB 原生存储（`parquet-vs-native.txt`）

| | 体积 | B/行 | B/页浏览 |
|---|---:|---:|---:|
| DuckDB 原生（盘上） | 117.7 MB | 42.5 | 48.3 |
| DuckDB 原生（真用了的） | 93.3 MB | 33.7 | 38.2 |
| **Parquet · zstd** | **48.5 MB** | **17.5** | **19.9** |
| 我们的 ClickHouse | 48.0 MB | 17.3 | 19.7 |
| Plausible CE 的 ClickHouse | 97.2 MB | 35.1 | 39.8 |

⇒ ⇒ **Parquet 与我们的 ClickHouse 同一档，是 Plausible 的一半。**
⇒ ⇒ **读侧一样快**：产品那三条查询，原生 41 / 4 / 15 ms，Parquet 42 / 4 / 15 ms。

**压法那一档也要分开看**（同一批行）：

| | 体积 | 对原生 |
|---|---:|---:|
| zstd | 48.5 MB | 41% |
| zstd · level 9 | 47.6 MB | 40% |
| gzip | 57.0 MB | 48% |
| snappy | 86.3 MB | 73% |
| **只用 parquet 的编码、不压** | 206.5 MB | 175% |

⇒ ⇒ **赢的是页级 ZSTD，不是 parquet 的编码**（编码单独用比原生还大）。

**每一列都赢**（每列一个文件，parquet 对 DuckDB 原生）：

| 列 | parquet | duckdb | 对原生 |
|---|---:|---:|---:|
| `session_id` | 10.4 MB | 13.6 MB | 76% |
| `created_at` | 7.1 MB | 11.0 MB | 65% |
| `session_start` | 6.8 MB | 13.1 MB | 52% |
| `referrer_path` | 4.9 MB | 13.1 MB | 38% |
| `visit_id` | 4.3 MB | 8.4 MB | 51% |
| `event_id` | 2.8 MB | 5.2 MB | 54% |
| `url_path` | 0.8 MB | 2.6 MB | 31% |
| 空列 | ~0 | 0.8–1.6 MB | ~0% |

## 二 · 片的粗细（`shards.txt`）

| 片 | 文件数 | 体积 | 写 | 7 天窗口查询（交清单） | （交整个目录） |
|---|---:|---:|---:|---:|---:|
| 一个文件 | 1 | 49.0 MB | 0.9 s | 4 ms | 4 ms |
| 一天 | 46 | 51.1 MB | 0.7 s | 2 ms | 7 ms |
| 一周 | 8 | 51.9 MB | 1.0 s | 1 ms | 3 ms |
| 一月 | 2 | 51.9 MB | 1.3 s | 3 ms | 4 ms |

⇒ ⇒ **体积在 6% 以内** ⇒ ⇒ 粒度不是压缩的决策，是装载与运维的决策。

⚠️ **查询那两列是我看错了噪声**（这台机器 ±20%）⇒ ⇒ **以
[mneme#163](https://github.com/sumimi-dev/mneme/issues/163) §4.6.5 的仔细量为准**：
按天 29.9 ms · 按周 6.0 · 按 30 天 4.0 · 自然月 3.6 ⇒ ⇒ **按天慢 8.5 倍、盘多 10%**。

## 三 · 页脚不缓存（`footer.txt`）

DuckDB 2.0.0 **没有**本地 parquet 的元数据缓存（`duckdb_settings()` 里没有
`parquet_metadata_cache_size`；`enable_external_file_cache` 默认开，但
`cache_local_files` 默认关 ⇒ ⇒ 本地文件不进那个缓存）。

（46 个文件的归档 · 7 天窗口 · 15 次交替取中位）

| | 中位 |
|---|---:|
| 整个目录（46 个文件） | 7.06 ms |
| 只给窗口内的 7 个文件 | 2.13 ms |

⇒ ⇒ **每个多出来的文件 0.126 ms**（列举 0.044 + 页脚 0.08）⇒ ⇒ 每次查询都付。

**三条挑文件的路**：

| | 代价 | 与什么成正比 |
|---|---:|---|
| 读目录（递归 readdir + 解析名字） | 1.43 ms / 46 个 | 归档的大小 |
| **算出来**（命名确定 ⇒ 逐个试存在性） | 0.01 ms / 7 个 | **窗口的大小** |
| DuckDB 的 glob | 2.03 ms 列举 + 每个文件 0.08 ms 的页脚 | 归档的大小 |

## 四 · 归档的形状（`duck_archive.rs`）

`sumimi backup` 那条语句（`PARTITION_BY (day)`）在把站的文件挂上之后：
**276 万行 → 46 个文件（一天一个）· 51.2 MB · 0.8 秒**，一天约 1.4 MB。

⚠️ `sumimi backup` **自己跑是 0 行**（它只挂主文件，而导出靠 `duckdb_databases()`
找站的文件）⇒ ⇒ 且它的内存上限 256 MB 会 OOM ⇒ ⇒ 且 `PARTITION_BY` 违背 D-058
自己定的写法纪律 ⇒ ⇒ 那条命令要重写（mneme#211 §6）。
