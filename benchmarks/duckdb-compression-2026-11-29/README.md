# DuckDB 的压缩 —— 逐列的压法与时间列的形状（2026-11-29）

两个问题，各有各的答案：

1. **DuckDB 2.0 的逐列旋钮（`USING COMPRESSION`）能不能赢过它自己的选择？**
   ⇒ ⇒ **不能，一列都没有。**
2. **那杠杆在哪儿？**
   ⇒ ⇒ **在数据的形状里 —— 准确地说，在时间列的「单位」里。**

工具在私有仓 `sumimi-pro`（`pro/examples/duck_methods.rs` ·
`duck_column_methods.rs` · `duck_time_shape.rs`），数据是产品的写路径写的
（`SUMIMI_PRIVACY=aligned`，100 万次访问 ⇒ 2,767,665 行 ⇒ 三个站的文件）。

## 一 · 逐列的旋钮：引擎只肯写很少几种

DuckDB 2.0 **有**逐列的语法（`CREATE TABLE t (c VARCHAR USING COMPRESSION zstd)`），
但引擎肯**写**的压法很少（`duck_methods.txt` 是引擎自己的话）：

| 类型 | 引擎肯写的压法 |
|---|---|
| `VARCHAR` / `BLOB` | `uncompressed` · `zstd` —— **只有这两个** |
| `TIMESTAMP` / `UUID` / `BIGINT` / `INTEGER` | `uncompressed` · `constant` · `rle` · `bitpacking` |
| `DOUBLE` / `FLOAT` | `uncompressed` · `constant` · `rle` · `alp` · `alprd` |

⇒ ⇒ `dictionary` / `fsst` / `chimp` / `patas` 被引擎拒了（*「deprecated and only
has decompress support»* —— 它们只读不写）⇒ ⇒ **`DICT_FSST` 这个自动选择
是写不出来的，只能由引擎自己挑** ⇒ ⇒ 逐列旋钮对字符串只剩两个选项：
zstd 或者不压。

## 二 · 逐列实测：51 列，引擎自己的选择全赢

`methods-per-column.txt`：每一列单独落一个文件，每种压法落一次。

| 列 | 引擎自己选的 | 逐列旋钮能给的最好 | 差多少 |
|---|---:|---:|---:|
| `browser`（VARCHAR） | **0.85 B/行** | zstd 6.82 | 8.0 倍 |
| `country`（VARCHAR） | **0.85 B/行** | zstd 6.82 | 8.0 倍 |
| `url_path`（VARCHAR） | **0.95 B/行** | zstd 6.82 | 7.2 倍 |
| `session_id`（BLOB） | **4.93 B/行** | zstd 9.00 | 1.8 倍 |
| `created_at`（TIMESTAMP） | **3.98 B/行** | bitpacking 3.98 | 平 |
| `session_start`（TIMESTAMP） | **4.74 B/行** | bitpacking 4.74 | 平 |
| `visit_id`（UUID） | **1.85 B/行** | bitpacking 1.85 | 平 |
| `event_id`（UUID） | **1.16 B/行** | bitpacking 1.16 | 平 |

⇒ ⇒ **51 列，51 次「the best」，全部是引擎自己的选择** ⇒ ⇒ 显式指定的压法
**一次都没有赢** ⇒ ⇒ **`zstd_min_string_length` 改成 0 与不改，一个字节都不差**
（逐列强制 zstd 时那个门槛根本不被看）。

## 三 · 时间列：杠杆是**单位**，不是压法，也不是值的精度

DuckDB 的时间列是**位打包**的 ⇒ ⇒ 一段的位宽 = **那一段里最大最小之差**
⇒ ⇒ 单位就是杠杆（值的精度不是）。

`duck_time_shape.txt`（2,767,665 行）：

| 列 | 形状 | B/行 | 位宽 |
|---|---|---:|---:|
| `created_at` | `TIMESTAMP`（微秒） | 3.98 | 31.8 位 |
| `created_at` | **`TIMESTAMP_MS`** | **2.65** | 21.2 位 |
| `created_at` | `TIMESTAMP_S` | 1.14 | 9.1 位 |
| `created_at` | `TIMESTAMP`（值截到毫秒） | 3.98 | 31.8 位 |
| `created_at` | `TIMESTAMP`（值截到秒） | 3.98 | 31.8 位 |
| `session_start` | `TIMESTAMP`（微秒） | 4.74 | 37.9 位 |
| `session_start` | **`TIMESTAMP_MS`** | **3.13** | 25.0 位 |
| `session_start` | `TIMESTAMP_S` | 2.37 | 18.9 位 |
| `session_start` | `TIMESTAMP`（值截到毫秒） | 4.74 | 37.9 位 |
| `session_start` | `TIMESTAMP`（值截到秒） | 4.74 | 37.9 位 |

⇒ ⇒ **把值截短，一个字节都不省**（值本来就是毫秒精度；截到秒也不省，因为
位宽看的是**范围**，不是抖动）⇒ ⇒ **换了单位才省** ⇒ ⇒ 而且省的是**整整十位**
（微秒 → 毫秒）—— 那就是一千倍的区间。

⇒ ⇒ **`TIMESTAMP_S` 更省（9.1 位）**，但它把毫秒丢了 ⇒ ⇒ 产品决定的是
**毫秒**（D-067）⇒ ⇒ **`TIMESTAMP_MS` 是与那个决定相容的那一档**。

## 四 · 整个实例（同一份流量，同一个写路径）

| | 盘上 | 真的用了 | 死块 |
|---|---:|---:|---:|
| `TIMESTAMP`（微秒） | 119.8 MB | 93.6 MB | 26.3 MB |
| **`TIMESTAMP_MS`（毫秒）** | **108.8 MB** | **84.9 MB** | 23.9 MB |

⇒ ⇒ **盘上少 11.0 MB（−9.2%）**，用掉的少 8.7 MB（−9.3%）。

**查询没有变慢**（同一个实例，交替跑七次取中位）：

| | summary | pages | sessions |
|---|---:|---:|---:|
| 微秒 | 67 ms · 70 ms | 7 ms · 7 ms | 25 ms · 24 ms |
| 毫秒 | 66 ms · 62 ms | 7 ms · 6 ms | 24 ms · 22 ms |

⇒ ⇒ 噪声之内（这台机器的 cpu 有 ±20% 的噪声，见 `identity-id-layout-2026-11-27/README.md`）。

## 五 · 这条线与 D-067 的关系

D-067 说：*「DuckDB / PostgreSQL / SQLite 的时间列是**定宽 8 字节** ⇒ ⇒ 截到秒
不改变宽度（DuckDB 实测反而大 1.3%）」*。

⇒ ⇒ **这一句对 DuckDB 不成立**：DuckDB 的时间列是**位打包**的，位宽是**区间**，
不是定宽 ⇒ ⇒ **单位是杠杆** ⇒ ⇒ 而 PostgreSQL / SQLite 确实是定宽 ⇒ ⇒
那一半是对的。

⇒ ⇒ **所有者的决定（保留毫秒）不受影响** —— `TIMESTAMP_MS` 保留的就是毫秒
⇒ ⇒ 变的是**存**，不是**承诺的精度** ⇒ ⇒ 只是 ClickHouse 本来就是
`DateTime64(3)`（毫秒），这一改，DuckDB 与它对齐了。
