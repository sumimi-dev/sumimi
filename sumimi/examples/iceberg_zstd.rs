//! **自己写 Iceberg 的数据文件** —— ZSTD + 完整的字段 id。
//!
//! **扩展自己就能写 ZSTD** —— 把标准的 Iceberg 表属性当 COPY 选项给它
//! （`"write.parquet.compression-codec" 'zstd'`，名字带点所以要加引号）⇒ ⇒
//! 数据文件是 ZSTD 的，而表还是标准 Iceberg 的（任何读者都读得动）⇒ ⇒ 这个
//! 程序是**对照**：把扩展写的那一份与 Parquet 引擎自己写的那一份摆在一起。
//!
//! ⇒ ⇒ **`FIELD_IDS` 接受嵌套的写法**：`{'m': {'key': 4, 'value': 5}}` ⇒
//! 写出来的文件里 key=4、value=5 都在。
//!
//! 这个程序拿**真的表**（迁过来的那批 umami 的行）做三件事：
//!
//! 1. 按我们的 id 表（顶层 + 嵌套）写一份 ZSTD 的 Parquet；
//! 2. 把两个文件的大小摆在一起（扩展写的那份 vs 我们写的 ZSTD 那份）；
//! 3. 把字段 id 读回来核对 —— 顶层与嵌套都要在。
//!
//! ```bash
//! cargo run --release --example iceberg_zstd -p sumimi-service -- <那个 Iceberg 目录>
//! ```

use duckdb::Connection;
use sumimi::service::schema::{Column, Kind, EVENT};

/// **字段 id 表** —— 顶层一份，map 的 key/value 接着顶层往后排。
///
/// **与 Iceberg 的 schema 用的是同一个算法**（见 `cold::iceberg_schema`），
/// 所以两边一定对得上。
fn field_ids(columns: &[Column]) -> String {
    let mut next_id = columns.len() as i64 + 1;
    let mut entries: Vec<String> = Vec::new();
    for (index, column) in columns.iter().enumerate() {
        let id = index as i64 + 1;
        match column.kind {
            Kind::Map(_) => {
                let key_id = next_id;
                let value_id = next_id + 1;
                next_id += 2;
                entries.push(format!(
                    "'{}': {{'key': {key_id}, 'value': {value_id}}}",
                    column.name
                ));
            }
            _ => entries.push(format!("'{}': {id}", column.name)),
        }
    }
    format!("{{{}}}", entries.join(", "))
}

/// **文件里有哪些字段 id** —— 顶层与嵌套都列出来。
fn field_ids_of(conn: &Connection, file: &str) -> Vec<(String, Option<i32>)> {
    let mut stmt = conn
        .prepare("SELECT name, field_id FROM parquet_schema(?) ORDER BY name")
        .unwrap();
    let rows = stmt
        .query_map([file], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<i32>>(1)?))
        })
        .unwrap();
    rows.map(|row| row.unwrap()).collect()
}

fn main() -> anyhow::Result<()> {
    let dir = std::env::args().nth(1).unwrap_or_default();
    if dir.is_empty() {
        anyhow::bail!("give the Iceberg table's directory");
    }
    let source = format!("{dir}/data/*.parquet");
    let out = std::env::temp_dir().join("sumimi-zstd-data.parquet");
    let _ = std::fs::remove_file(&out);

    let conn = Connection::open_in_memory()?;
    let version: String = conn.query_row("SELECT version()", [], |row| row.get(0))?;
    println!("duckdb {version}");

    // **原来的那一份**（扩展写的，Snappy）。
    let mut original = 0u64;
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(format!("{dir}/data"))
        .unwrap()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "parquet"))
        .collect();
    files.sort();
    for file in &files {
        original += std::fs::metadata(file).map(|m| m.len()).unwrap_or(0);
    }

    // **我们自己写的那一份** —— ZSTD，字段 id 一个不少。
    conn.execute_batch(&format!(
        "COPY (SELECT * FROM read_parquet('{source}')) TO '{}' \
         (FORMAT PARQUET, COMPRESSION zstd, FIELD_IDS {})",
        out.display(),
        field_ids(EVENT)
    ))?;
    let ours = std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0);

    let rows: i64 = conn.query_row(
        &format!("SELECT count(*) FROM read_parquet('{source}')"),
        [],
        |row| row.get(0),
    )?;

    println!("\n行数            {rows}");
    println!("扩展写的        {original} B  ({:.1} B/行)", original as f64 / rows as f64);
    println!("我们自己写的    {ours} B  ({:.1} B/行)", ours as f64 / rows as f64);
    println!(
        "差              {:.2} 倍（小 {:.1}%）",
        original as f64 / ours as f64,
        100.0 * (1.0 - ours as f64 / original as f64)
    );

    // **字段 id 核对** —— 顶层与嵌套。
    println!("\n字段 id（我们自己写的那份）：");
    for (name, id) in field_ids_of(&conn, &out.to_string_lossy()) {
        if name == "duckdb_schema" {
            continue;
        }
        println!("  {name:<16} {id:?}");
    }
    Ok(())
}
