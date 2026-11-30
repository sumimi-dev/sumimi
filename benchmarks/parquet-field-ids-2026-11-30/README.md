# Parquet 带 field id 的存储代价 —— 2026-11-30

**问题**：Iceberg 的数据文件要带字段 id（`PARQUET:field_id`），读者按 id 把 parquet 的列
映射到表的列。DuckDB 的 COPY 默认不写它（**实测，产品那一份 DuckDB 2.0**），但 COPY 有
`FIELD_IDS` 选项。加上它要占多少盘？

**答**：**306 字节**（51 列 × 2 字节 × 3 个站的文件），在 49.0 MB 的 parquet 上是
**0.0006%**。id 住在 footer 的 schema 元数据里，不在数据页里 —— **不加列、不动数据 schema**。

## 数据与工具

- 数据：产品的写路径写的（`SUMIMI_PRIVACY=aligned`，100 万次访问 ⇒ **2,767,665 行 =
  999,890 次访问 · 2,439,233 个页面浏览**，三站 · 45 天）。
- 工具在私有仓 `sumimi-pro`：`pro/examples/duck_parquet.rs`（parquet 的几档压法）与
  `pro/examples/competitors.rs`（同一趟里出 DuckDB、parquet、ClickHouse 三行）。
- 引擎：**产品那一份 DuckDB 2.0**（crate `duckdb 1.20000.1`）。

## 一 · 四行（同一趟，同一份数据）

工具：`cargo run --release --example competitors -p sumimi-pro -- 1000000`
（`SUMIMI_ONLY=ours-ch,plausible` · `SUMIMI_PRIVACY=aligned`）。原始输出在
`competitors.txt`。

| | 盘上 | 真的用了 | B/页浏览 |
|---|---:|---:|---:|
| 我们 · DuckDB | 119.8 MB | 93.6 MB（空块 26.3 MB） | 49 B |
| **我们 · parquet · zstd** | **49.0 MB** | **48.9 MB 是数据页**，0.15 MB 是页脚与页头 | — |
| **我们 · parquet · zstd + field id** | **49.0 MB** | 同上（多 **306 字节**） | — |
| **我们 · ClickHouse** | **48.1 MB** | 48.1 MB | 20 B |
| **Plausible CE · ClickHouse** | **97.4 MB** | 97.4 MB | 40 B |

数据：**2,767,665 行 · 999,890 次访问 · 2,439,233 个页面浏览**（三站 · 45 天）。

**parquet 的字节是怎么花的**（三个文件合起来，`parquet_metadata`）：

| | 字节 | 占盘上 |
|---|---:|---:|
| 盘上 | 49,017,756 | 100% |
| 数据页（压过的） | 48,872,374 | 99.72% |
| 页脚与页头 | 145,382 | 0.30% |
| 未压的行（逻辑大小） | 206,339,486 | — |

parquet 里**没有空块**（一次写成，写完就不再改），所以「盘上」与「真的用了」只差那
0.3% 的页脚。页脚里也住着那 306 字节的 field id。

## 二 · parquet 的几档压法（同一批行）

| | 体积 | B/行 | 对原生 |
|---|---:|---:|---:|
| zstd | 48.5 MB | 17.51 | 41.2% |
| zstd · level 9 | 47.6 MB | 17.19 | 40.4% |
| snappy | 86.3 MB | 31.19 | 73.3% |
| gzip | 57.0 MB | 20.58 | 48.4% |
| uncompressed | 206.5 MB | 74.61 | 175.4% |
| **zstd + field ids** | **48.5 MB** | **17.51** | **41.2%** |

## 三 · field id 是什么

`COPY (SELECT …) TO 'x.parquet' (FORMAT PARQUET, COMPRESSION ZSTD, FIELD_IDS {"col": 1, …})`

- 映射是**那张表的列 → 它的 id**（1..N，按列序）—— 与 Iceberg 表的 schema 同一份。
- 每个 id 在 thrift 的 schema element 里占 2 字节（列数 × 2 = 每个文件的字节数）。
- **不在数据页里** ⇒ 行、列、类型、字节数（数据那部分）一个字都不变。
- 不写这个选项的文件不是「读不了」，是**被静默读成空的**（DuckDB 的 iceberg 扩展读到的是
  行数对、每一列全 NULL）。

## 四 · 相关的

- 讨论与设计：[mneme#218](https://github.com/sumimi-dev/mneme/issues/218) §四 ·
  [mneme#217](https://github.com/sumimi-dev/mneme/issues/217) §八。
- 上一轮的 parquet 与 DuckDB 原生的对比：`sumimi/benchmarks/parquet-cold-tier-2026-11-29/`。
- 量测工具：私有仓 `pro/examples/duck_parquet.rs` · `pro/examples/competitors.rs`；
  公开仓 `service/examples/parquet_fieldids.rs`（字段 id 的最小复现）。
