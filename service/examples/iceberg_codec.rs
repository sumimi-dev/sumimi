//! **Iceberg 写器的压缩** —— 它到底认哪个开关。
//!
//! 三个问题，每个都拿盘上的字节回答：
//!
//! 1. `COPY … TO 'dir' (FORMAT ICEBERG, COMPRESSION zstd)` 写出来的数据文件，
//!    是什么压缩？
//! 2. 别的写法有没有用？——**认的是标准的 Iceberg 表属性**：
//!    `write.parquet.compression-codec` ⇒ ⇒ 它的名字带点，⇒ ⇒ 在 COPY 的选项里
//!    要加引号（`"write.parquet.compression-codec" 'zstd'`）⇒ ⇒ 不加引号就被
//!    改写成下划线，扩展就认不到了（静默地写回 Snappy）。
//! 3. **Parquet 引擎自己**写一个带字段 id 的文件，压缩能不能是 zstd？而字段 id
//!    （包括 map 的 key/value 那两个）还在不在？
//!
//! ```bash
//! cargo run --release --example iceberg_codec -p sumimi-service
//! ```

use duckdb::Connection;

/// **数据文件用的是什么压缩** —— 从 Parquet 的元数据里读。
fn codec_of(conn: &Connection, file: &str) -> String {
    let mut stmt = match conn.prepare(
        "SELECT DISTINCT compression FROM parquet_metadata(?) ORDER BY 1",
    ) {
        Ok(stmt) => stmt,
        Err(_) => return "unknown".to_string(),
    };
    let rows = stmt.query_map([file], |row| row.get::<_, String>(0));
    let mut out: Vec<String> = Vec::new();
    if let Ok(rows) = rows {
        for row in rows.flatten() {
            out.push(row);
        }
    }
    out.join(",")
}

/// **文件里有没有字段 id** —— 顶层与嵌套（map 的 key/value）。
fn field_ids(conn: &Connection, file: &str) -> String {
    let mut stmt = match conn.prepare("SELECT name, field_id FROM parquet_schema(?)") {
        Ok(stmt) => stmt,
        Err(_) => return "unknown".to_string(),
    };
    let rows = stmt.query_map([file], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, Option<i32>>(1)?,
        ))
    });
    let mut out: Vec<String> = Vec::new();
    if let Ok(rows) = rows {
        for row in rows.flatten() {
            out.push(match row.1 {
                Some(id) => format!("{}={}", row.0, id),
                None => format!("{}=none", row.0),
            });
        }
    }
    out.join(" ")
}

fn main() -> anyhow::Result<()> {
    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb {version}");

    // **我们的形状的一小块** —— 带三个 map 列（字段 id 的难点在那儿）。
    conn.execute_batch(
        "CREATE TABLE t (id UUID, name VARCHAR, m MAP(VARCHAR,VARCHAR), ts TIMESTAMP);",
    )?;
    conn.execute_batch(
        "INSERT INTO t SELECT uuid(), 'x', MAP{'k': 'v'}, now() FROM range(1000);",
    )?;

    let root = std::env::temp_dir().join("sumimi-iceberg-codec");
    let _ = std::fs::remove_dir_all(&root);

    // **几种写法** —— 看数据文件是什么压缩。
    for (what, option) in [
        ("nothing", ""),
        ("COMPRESSION zstd", "COMPRESSION zstd"),
        ("write.parquet.compression-codec unquoted", "write.parquet.compression-codec 'zstd'"),
        (
            "write.parquet.compression-codec quoted",
            "\"write.parquet.compression-codec\" 'zstd'",
        ),
    ] {
        let dir = root.join(what.replace([' ', '.'], "_"));
        let _ = std::fs::remove_dir_all(&dir);
        let statement = format!(
            "COPY (SELECT * FROM t) TO '{}' (FORMAT ICEBERG{})",
            dir.display(),
            if option.is_empty() {
                String::new()
            } else {
                format!(", {option}")
            }
        );
        match conn.execute_batch(&statement) {
            Ok(()) => {
                let file = std::fs::read_dir(dir.join("data"))
                    .unwrap()
                    .flatten()
                    .map(|entry| entry.path())
                    .find(|path| path.extension().is_some_and(|ext| ext == "parquet"));
                match file {
                    Some(file) => {
                        let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
                        println!(
                            "{what:28} → {}  ({} B)",
                            codec_of(&conn, &file.to_string_lossy()),
                            size
                        );
                    }
                    None => println!("{what:28} → 没有数据文件"),
                }
            }
            Err(error) => println!("{what:28} → 写不了：{error}"),
        }
    }

    // **Parquet 引擎自己写** —— zstd + 字段 id（含嵌套的）。
    let file = root.join("plain.parquet");
    let _ = std::fs::remove_file(&file);
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM t) TO '{}' (FORMAT PARQUET, COMPRESSION zstd, \
         FIELD_IDS {{'id': 1, 'name': 2, 'm': 3, 'ts': 4}})",
        file.display()
    ))?;
    println!(
        "\nparquet 自己写：{}  ({} B)",
        codec_of(&conn, &file.to_string_lossy()),
        std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0)
    );
    println!("字段 id：{}", field_ids(&conn, &file.to_string_lossy()));

    Ok(())
}
