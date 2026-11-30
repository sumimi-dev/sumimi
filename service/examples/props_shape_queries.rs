//! **EAV against the map shape: the same questions, timed.**
//!
//! The bytes are measured ([`props_shape_bytes`]); this measures the **work**.
//! Six questions a customer (or our own API) asks, each written twice — once
//! for the EAV table, once for the three map columns — with the **same
//! answer** expected from both.
//!
//! **One process per (shape, question)**, so the peak RSS belongs to that
//! question alone. The engine runs with the settings our smallest tier uses:
//! `memory_limit = 128MB` and two threads ([`config::threads_for`]).
//!
//! ```bash
//! cargo run --release --example props_shape_bytes -p sumimi-service   # the data
//! cargo run --release --example props_shape_queries -p sumimi-service -- --run eav 0
//! ```
//!
//! The two databases the bytes example leaves behind hold the same events and
//! the same properties: a million events, 24% of them with properties, 690,000
//! property rows.

use std::time::Instant;

use duckdb::Connection;

/// The databases, one per shape.
///
/// The prefix (`PROPS_PREFIX`) is the one the bytes example used, so a bigger
/// run can be measured on its own.
fn database(shape: &str) -> String {
    let prefix = std::env::var("PROPS_PREFIX").unwrap_or_else(|_| "props".to_string());
    let name = match shape {
        "eav" => "eav",
        "merged" => "merged",
        "arrays" => "merged",
        _ => panic!("unknown shape: {shape}"),
    };
    format!("/tmp/{prefix}_{name}.duckdb")
}

/// **The questions.** Each one: the name, the EAV statement, the map statement.
///
/// The two statements must answer the same question — the example prints the
/// answer of each, side by side, so a difference is visible.
const QUERIES: [(&str, &str, &str, &str); 10] = [
    (
        "按属性值筛，数一数",
        "SELECT count(*) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 10",
        "SELECT count(*) FROM website_event WHERE props_number['price'] < 10",
        "SELECT count(*) FROM website_event WHERE list_extract(number_values, list_position(number_keys, 'price')) < 10",
    ),
    (
        "按属性值筛，聚合",
        "SELECT sum(number_value) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 100",
        "SELECT sum(props_number['price']) FROM website_event WHERE props_number['price'] < 100",
        "SELECT sum(list_extract(number_values, list_position(number_keys, 'price'))) FROM website_event WHERE list_extract(number_values, list_position(number_keys, 'price')) < 100",
    ),
    (
        "按属性值筛，再要事件表的列（join 那笔）",
        "SELECT count(*), sum(e.lcp) FROM website_event e \
         JOIN website_event_data d ON e.event_id = d.event_id \
         WHERE d.data_key = 'price' AND d.number_value < 10",
        "SELECT count(*), sum(lcp) FROM website_event WHERE props_number['price'] < 10",
        "SELECT count(*), sum(lcp) FROM website_event WHERE list_extract(number_values, list_position(number_keys, 'price')) < 10",
    ),
    (
        "属性报表：所有属性按 key 统计",
        "SELECT data_key, count(*), sum(number_value) FROM website_event_data GROUP BY data_key",
        "SELECT k, count(*), sum(v) FROM ( \
           SELECT unnest(map_keys(props_number)) AS k, unnest(map_values(props_number)) AS v \
             FROM website_event \
           UNION ALL \
           SELECT unnest(map_keys(props_string)), NULL FROM website_event \
           UNION ALL \
           SELECT unnest(map_keys(props_date)), NULL FROM website_event \
         ) GROUP BY k",
        "SELECT k, count(*), sum(v) FROM ( SELECT unnest(number_keys) AS k, unnest(number_values) AS v FROM website_event UNION ALL SELECT unnest(string_keys), NULL FROM website_event UNION ALL SELECT unnest(date_keys), NULL FROM website_event ) GROUP BY k",
    ),
    (
        "按属性值筛，按页面分组",
        "SELECT url_path, count(*) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 10 GROUP BY url_path",
        "SELECT url_path, count(*) FROM website_event \
         WHERE props_number['price'] < 10 GROUP BY url_path",
        "SELECT url_path, count(*) FROM website_event WHERE list_extract(number_values, list_position(number_keys, 'price')) < 10 GROUP BY url_path",
    ),
    (
        "取一页事件的属性（我们的 API 那一问）",
        "SELECT event_id, data_key, string_value, number_value, date_value, data_type \
         FROM website_event_data WHERE event_id IN ( \
           SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
        "SELECT event_id, props_string, props_number, props_date FROM website_event \
         WHERE event_id IN ( \
           SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
        "SELECT event_id, string_keys, string_values, number_keys, number_values, date_keys, date_values FROM website_event WHERE event_id IN ( SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
    ),
    (
        "按属性值筛，加上 has_props 标志",
        "SELECT count(*) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 10",
        "SELECT count(*) FROM website_event \
         WHERE has_props AND props_number['price'] < 10",
        "SELECT count(*) FROM website_event WHERE has_props AND list_extract(number_values, list_position(number_keys, 'price')) < 10",
    ),
    (
        "按属性值筛，用 element_at 取值",
        "SELECT count(*) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 10",
        "SELECT count(*) FROM website_event \
         WHERE element_at(props_number, 'price')[1] < 10",
        "SELECT count(*) FROM website_event WHERE list_extract(number_values, list_position(number_keys, 'price')) < 10",
    ),
    (
        "按属性值筛，先判键在不在再取值",
        "SELECT count(*) FROM website_event_data \
         WHERE data_key = 'price' AND number_value < 10",
        "SELECT count(*) FROM website_event \
         WHERE list_contains(map_keys(props_number), 'price') \
           AND props_number['price'] < 10",
        "SELECT count(*) FROM website_event WHERE list_contains(number_keys, 'price') AND list_extract(number_values, list_position(number_keys, 'price')) < 10",
    ),
    (
        "整页读（我们的 API 的两问：事件 + 属性）",
        "SELECT event_id, url_path, lcp FROM website_event WHERE event_id IN ( \
           SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g)); \
         SELECT event_id, data_key, number_value FROM website_event_data WHERE event_id IN ( \
           SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
        "SELECT event_id, url_path, lcp, props_string, props_number FROM website_event \
         WHERE event_id IN ( \
           SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
        "SELECT event_id, url_path, lcp, string_keys, string_values, number_keys, number_values, date_keys, date_values FROM website_event WHERE event_id IN ( SELECT md5('e' || g::VARCHAR)::UUID FROM range(1000) t(g))",
    ),
];

/// Run a statement (or a few, separated by `;`) and return the first row.
fn run(conn: &Connection, sql: &str) -> anyhow::Result<String> {
    let mut stmt = conn.prepare(sql)?;
    let mut rows = stmt.query([])?;
    let mut answer = String::new();
    let mut printed = 0;
    while let Some(row) = rows.next()? {
        if printed >= 10 {
            answer.push_str(" …");
            break;
        }
        if printed > 0 {
            answer.push_str(" ; ");
        }
        let count = row.as_ref().column_count();
        for index in 0..count {
            if index > 0 {
                answer.push_str(" | ");
            }
            let value: duckdb::types::Value = row.get(index)?;
            answer.push_str(&format!("{value:?}"));
        }
        printed += 1;
    }
    Ok(answer)
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let mut shape = String::new();
    let mut index: usize = 0;
    let mut runs: usize = 3;
    let mut list = false;
    let mut explain = false;
    let mut cursor = 1;
    while cursor < args.len() {
        match args[cursor].as_str() {
            "--shape" => {
                shape = args[cursor + 1].clone();
                cursor += 2;
            }
            "--query" => {
                index = args[cursor + 1].parse()?;
                cursor += 2;
            }
            "--runs" => {
                runs = args[cursor + 1].parse()?;
                cursor += 2;
            }
            "--list" => {
                list = true;
                cursor += 1;
            }
            "--explain" => {
                explain = true;
                cursor += 1;
            }
            other => panic!("unknown argument: {other}"),
        }
    }

    if list {
        for (number, (name, _, _, _)) in QUERIES.iter().enumerate() {
            println!("{number}: {name}");
        }
        return Ok(());
    }
    if shape.is_empty() {
        panic!("--shape eav|merged --query N");
    }

    let path = database(&shape);
    if !std::path::Path::new(&path).exists() {
        panic!("{path} is missing — run the props_shape_bytes example first");
    }

    let (name, eav_sql, merged_sql, arrays_sql) = QUERIES[index];
    let sql = match shape.as_str() {
        "eav" => eav_sql,
        "merged" => merged_sql,
        "arrays" => arrays_sql,
        _ => panic!("unknown shape: {shape}"),
    };

    let conn = Connection::open(&path)?;
    // The settings our smallest tier uses: 128 MB of engine, two threads.
    conn.execute_batch("SET memory_limit = '128MB'; SET threads = 2;")?;
    // Where the engine spills, if it has to.
    let spill = format!("/tmp/duckdb_spill_{shape}_{index}");
    let _ = std::fs::remove_dir_all(&spill);
    conn.execute_batch(&format!("SET temp_directory = '{spill}';"))?;

    // The plan, when asked for: it says whether the engine skips row groups.
    if explain {
        let mut stmt = conn.prepare(&format!("EXPLAIN {sql}"))?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let key: String = row.get(0)?;
            let value: duckdb::types::Value = row.get(1)?;
            println!("--- {key}\n{value:?}");
        }
        return Ok(());
    }

    // The runs.
    let mut times = Vec::new();
    let mut answer = String::new();
    for _ in 0..runs {
        let started = Instant::now();
        answer = run(&conn, sql)?;
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = times[runs / 2];

    // What the engine's memory went to.
    let mut stmt = conn.prepare(
        "SELECT tag, memory_usage_bytes, temporary_storage_bytes FROM duckdb_memory() \
         ORDER BY memory_usage_bytes DESC LIMIT 4",
    )?;
    let memory = stmt.query_map([], |row| {
        Ok(format!(
            "{}: {} B",
            row.get::<_, String>(0)?,
            row.get::<_, i64>(1)?
        ))
    })?;
    let mut tags = Vec::new();
    for row in memory {
        tags.push(row?);
    }

    // And what it spilled.
    let mut spilled = 0u64;
    if let Ok(entries) = std::fs::read_dir(&spill) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                spilled += meta.len();
            }
        }
    }
    let _ = std::fs::remove_dir_all(&spill);

    println!(
        "{shape:6} | {index} | {name} | median {median:.1} ms | all {times:?} ms | \
         spilled {spilled} B | {} | answer: {answer}",
        tags.join(", ")
    );
    Ok(())
}
