//! The full-text index — **the search that reads the shards**.
//!
//! ⇒ ⇒ **The index is derived, not a fact** ⇒ ⇒ — the shards are the truth
//! ⇒ ⇒ — and the index of a part lives **inside that part's directory**
//! ⇒ ⇒ ⇒ so a part's rows and its index go together ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
//!
//! ⇒ ⇒ **Two kinds of index** ⇒ ⇒ — the part's index does not keep the body
//! ⇒ ⇒ (the shard has it) ⇒ ⇒ — and the hot one does ⇒ ⇒ (the hot table has
//! ⇒ ⇒ nowhere to fetch it from) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.

use anyhow::{Context, Result};
use duckdb::Connection;
use std::path::{Path, PathBuf};
use tantivy::collector::TopDocs;
use tantivy::query::QueryParser;
use tantivy::schema::*;
use tantivy::{doc, Index, TantivyDocument};

/// **The directory inside a part that holds the index.**
pub const DIR: &str = "fts";

/// **The directory of the hot tier's index** — the org's own, beside its
/// data ⇒ ⇒ — and it is not a part ⇒ ⇒ (it has no shards) ⇒ ⇒ ⇒.
pub const HOT: &str = "hot";

/// **How much of the body goes into the index** — the characters, not the
/// bytes ⇒ ⇒ (a Chinese character is three bytes) ⇒ ⇒ ⇒.
const BODY_LIMIT: usize = 2048;

/// **The memory the writer may use** — the postings are held in it before
/// they are written ⇒ ⇒ (bigger ⇒ fewer segments) ⇒ ⇒ ⇒.
const WRITER_MEMORY: usize = 50_000_000;

/// **The tables the search reads.**
const SEARCHABLE: &[&str] = &["otel_log", "otel_span"];

/// **The file that says which shards the index was built from** — beside the
/// index, not inside it ⇒ ⇒ (the index's own directory is tantivy's) ⇒ ⇒ ⇒.
const MANIFEST: &str = "fts.shards";
/// **The file that says when the index was built** — beside the manifest ⇒ ⇒.
const STAMP: &str = "fts.built";

/// **The tokenizer of the body** — the Chinese one ⇒ ⇒ — the logs of our
/// users are in Chinese ⇒ ⇒ ⇒.
const TOKENIZER: &str = "zh";

/// **The Chinese words** ⇒ ⇒ — cut by jieba ⇒ ⇒ — and the English ones are
/// left as they are ⇒ ⇒ ⇒ (a mixed log is the normal case) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The adapter is ours** ⇒ ⇒ — jieba's own binding is for an older
/// ⇒ ⇒ version of the search library ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
#[derive(Clone)]
pub struct JiebaTokenizer {
    jieba: std::sync::Arc<jieba_rs::Jieba>,
}

impl tantivy_tokenizer_api::Tokenizer for JiebaTokenizer {
    type TokenStream<'a> = JiebaTokenStream<'a>;

    fn token_stream<'a>(&'a mut self, text: &'a str) -> Self::TokenStream<'a> {
        let tokens = self
            .jieba
            .tokenize(text, jieba_rs::TokenizeMode::Default, true)
            .into_iter()
            .map(|token| {
                (
                    token.word.to_lowercase(),
                    token.byte_start,
                    token.byte_end,
                )
            })
            .collect::<Vec<_>>();
        JiebaTokenStream {
            tokens,
            index: 0,
            token: tantivy_tokenizer_api::Token::default(),
            _marker: std::marker::PhantomData,
        }
    }
}

/// **The words of one text** — the stream the search library reads.
pub struct JiebaTokenStream<'a> {
    tokens: Vec<(String, usize, usize)>,
    index: usize,
    token: tantivy_tokenizer_api::Token,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl tantivy_tokenizer_api::TokenStream for JiebaTokenStream<'_> {
    fn advance(&mut self) -> bool {
        let Some((text, from, to)) = self.tokens.get(self.index).cloned() else {
            return false;
        };
        self.index += 1;
        self.token.text = text;
        self.token.offset_from = from;
        self.token.offset_to = to;
        self.token.position = self.index - 1;
        self.token.position_length = 1;
        true
    }

    fn token(&self) -> &tantivy_tokenizer_api::Token {
        &self.token
    }

    fn token_mut(&mut self) -> &mut tantivy_tokenizer_api::Token {
        &mut self.token
    }
}

/// **Register the Chinese tokenizer** — the words are cut the Chinese way
/// ⇒ ⇒ — and the registry is not written with the index ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒ so it is registered again every time an index is opened ⇒ ⇒ ⇒.
fn register_tokenizer(index: &Index) -> Result<()> {
    let jieba = std::sync::Arc::new(jieba_rs::Jieba::new());
    index
        .tokenizers()
        .register(TOKENIZER, JiebaTokenizer { jieba });
    Ok(())
}

/// **The fields of the index** — the handles the documents are written with.
struct Fields {
    body: Field,
    kind: Field,
    severity: Field,
    route: Field,
    resource: Field,
    trace: Field,
    day: Field,
    status: Field,
    moment: Field,
    place: Field,
}

/// **The schema of the index** — the fields we index, and the ones we keep.
///
/// ⇒ ⇒ **Two kinds of index** ⇒ ⇒ — the part's index does not keep the body
/// ⇒ ⇒ (the shard has it) ⇒ ⇒ — and the hot one does ⇒ ⇒ (the hot table has
/// ⇒ ⇒ no place to fetch it from) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn schema(stores_body: bool) -> (Schema, Fields) {
    let mut builder = Schema::builder();
    // **The body** ⇒ ⇒ — the text itself ⇒ ⇒ — indexed, and kept only when
    // ⇒ ⇒ the row cannot be fetched from anywhere ⇒ ⇒ ⇒.
    let mut body_options = TextOptions::default()
        .set_indexing_options(TextFieldIndexing::default().set_tokenizer(TOKENIZER));
    if stores_body {
        body_options = body_options.set_stored();
    }
    let body = builder.add_text_field("body", body_options);
    // **The kind** ⇒ ⇒ — a log or a span ⇒ ⇒ — so the reader knows which
    // ⇒ ⇒ ⇒.
    let kind = builder.add_text_field(
        "kind",
        TextOptions::default()
            .set_indexing_options(TextFieldIndexing::default().set_tokenizer("default"))
            .set_stored(),
    );
    // **The severity** ⇒ ⇒ — the number ⇒ ⇒ — fast (so it can be filtered)
    // ⇒ ⇒ and stored (so the row can name it) ⇒ ⇒ ⇒.
    let severity =
        builder.add_u64_field("severity", NumericOptions::default().set_fast().set_stored());
    // **The route** ⇒ ⇒ — where the request went ⇒ ⇒ — indexed (so it can
    // be asked for) and stored (so the row can name it) ⇒ ⇒ ⇒.
    let route = builder.add_text_field(
        "route",
        TextOptions::default()
            .set_indexing_options(TextFieldIndexing::default().set_tokenizer("default"))
            .set_stored(),
    );
    // **The resource** ⇒ ⇒ — the one the row is about ⇒ ⇒ ⇒.
    let resource = builder.add_text_field(
        "resource",
        TextOptions::default()
            .set_indexing_options(TextFieldIndexing::default().set_tokenizer("default"))
            .set_stored(),
    );
    // **The trace** ⇒ ⇒ — the chain the row belongs to ⇒ ⇒ ⇒.
    let trace = builder.add_text_field(
        "trace",
        TextOptions::default()
            .set_indexing_options(TextFieldIndexing::default().set_tokenizer("default"))
            .set_stored(),
    );
    // **The day** ⇒ ⇒ — the day the row is from ⇒ ⇒ — indexed and fast ⇒ ⇒
    // ⇒ ⇒ (it is how a day's rows are dropped) ⇒ ⇒ ⇒.
    let day = builder.add_text_field(
        "day",
        TextOptions::default()
            .set_indexing_options(TextFieldIndexing::default().set_tokenizer("default"))
            .set_fast("raw")
            .set_stored(),
    );
    // **The status** ⇒ ⇒ — a span's own ⇒ ⇒ — its own column ⇒ ⇒ ⇒.
    let status = builder.add_i64_field("status", NumericOptions::default().set_stored());
    // **The moment** ⇒ ⇒ — nanoseconds, as everywhere ⇒ ⇒ — stored only ⇒ ⇒ ⇒.
    let moment = builder.add_i64_field("moment", NumericOptions::default().set_stored());
    // **Where the row is** ⇒ ⇒ — the file's name and the row's number in it ⇒ ⇒
    // ⇒ ⇒ (the body is fetched from there) ⇒ ⇒ ⇒.
    let place = builder.add_text_field("place", TextOptions::default().set_stored());
    (
        builder.build(),
        Fields {
            body,
            kind,
            severity,
            route,
            resource,
            trace,
            day,
            status,
            moment,
            place,
        },
    )
}

/// **What the build found.**
#[derive(Debug, Default, Clone, Copy)]
pub struct Built {
    /// **How many rows went in.**
    pub rows: u64,
    /// **How many bytes the index is.**
    pub bytes: u64,
}

/// **The rows a table's shards hold, as the index wants them.**
///
/// ⇒ ⇒ **The place of the row** ⇒ ⇒ — the file's name and the row's number
/// ⇒ ⇒ — is in the query ⇒ ⇒ ⇒ (the file's name, not its path ⇒ ⇒ ⇒ — the
/// instance may move) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn select_sql(table: &str, shards: &[PathBuf]) -> Result<String> {
    let mut files = Vec::new();
    for shard in shards {
        files.push(format!("'{}'", shard.to_string_lossy().replace('\'', "''")));
    }
    if files.is_empty() {
        anyhow::bail!("the index needs at least one shard");
    }
    let from = format!(
        "FROM read_parquet([{}], filename=true, file_row_number=true)",
        files.join(", ")
    );
    let sql = match table {
        "otel_log" => format!(
            "SELECT filename, file_row_number, epoch_ns(timestamp) AS moment, \
             severity_number AS severity, body AS text, trace_id, resource_id, \
             attrs_string['http.route'] AS route, \
             strftime(timestamp, '%Y-%m-%d') AS day, NULL AS status {from}"
        ),
        "otel_span" => format!(
            "SELECT filename, file_row_number, epoch_ns(start_timestamp) AS moment, \
             NULL AS severity, name AS text, trace_id, resource_id, \
             NULL AS route, \
             strftime(start_timestamp, '%Y-%m-%d') AS day, status_code AS status {from}"
        ),
        other => anyhow::bail!("{other} is not searched"),
    };
    Ok(sql)
}

/// **The rows a table holds in the hot tier** — the same shape, without the
/// place ⇒ ⇒ (there is no file to name) ⇒ ⇒ ⇒.
fn select_hot_sql(table: &str, alias: &str) -> Result<String> {
    let sql = match table {
        "otel_log" => format!(
            "SELECT epoch_ns(timestamp) AS moment, severity_number AS severity, \
             body AS text, trace_id, resource_id, \
             attrs_string['http.route'] AS route, \
             strftime(timestamp, '%Y-%m-%d') AS day, NULL AS status \
             FROM {alias}.otel_log"
        ),
        "otel_span" => format!(
            "SELECT epoch_ns(start_timestamp) AS moment, NULL AS severity, \
             name AS text, trace_id, resource_id, NULL AS route, \
             strftime(start_timestamp, '%Y-%m-%d') AS day, status_code AS status \
             FROM {alias}.otel_span"
        ),
        other => anyhow::bail!("{other} is not searched"),
    };
    Ok(sql)
}

/// **Add a row to the index** — the one place the documents are made.
#[allow(clippy::too_many_arguments)]
fn add_row(
    writer: &mut tantivy::IndexWriter,
    fields: &Fields,
    table: &str,
    file: &str,
    number: i64,
    moment: i64,
    severity: Option<i64>,
    text: Option<String>,
    trace: Option<String>,
    resource: Option<String>,
    route: Option<String>,
    day: Option<String>,
    status: Option<i64>,
) {
    let Some(text) = text else { return };
    if text.is_empty() {
        return;
    }
    let text: String = text.chars().take(BODY_LIMIT).collect();
    let _ = writer.add_document(doc!(
        fields.body => text,
        fields.kind => table,
        fields.severity => severity.unwrap_or(0).max(0) as u64,
        fields.route => route.unwrap_or_default(),
        fields.resource => resource.unwrap_or_default(),
        fields.trace => trace.unwrap_or_default(),
        fields.day => day.unwrap_or_default(),
        fields.status => status.unwrap_or(0),
        fields.moment => moment,
        fields.place => format!("{file}|{number}"),
    ));
}

/// **The directory the index is written into before it is published.**
fn staging_dir(out: &Path) -> PathBuf {
    out.with_extension("building")
}

/// **Build the index of a part's shards** — the index that lives beside them.
///
/// ⇒ ⇒ **The index is written to a temporary name and renamed** ⇒ ⇒ — an
/// index that is half written is an index that cannot be read ⇒ ⇒ ⇒.
pub fn build(conn: &Connection, part_dir: &Path, out: &Path) -> Result<Built> {
    let (schema, fields) = schema(false);
    let mut built = Built::default();
    let staging = staging_dir(out);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).context("making the staging directory")?;
    let index = Index::create_in_dir(&staging, schema).context("creating the index")?;
    register_tokenizer(&index)?;
    let mut writer = index.writer(WRITER_MEMORY).context("opening the writer")?;

    for table in SEARCHABLE {
        // **Each table reads its own shards** ⇒ ⇒ — the logs and the spans
        // ⇒ ⇒ have different columns ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let shards = shards_of(part_dir, table);
        if shards.is_empty() {
            continue;
        }
        let sql = select_sql(table, &shards)?;
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next().context("reading a row")? {
            let file: String = row.get(0)?;
            let number: i64 = row.get(1)?;
            let moment: i64 = row.get(2)?;
            let severity: Option<i64> = row.get(3)?;
            let text: Option<String> = row.get(4)?;
            let trace: Option<String> = row.get(5)?;
            let resource: Option<String> = row.get(6)?;
            let route: Option<String> = row.get(7)?;
            let day: Option<String> = row.get(8)?;
            let status: Option<i64> = row.get(9)?;
            let file = Path::new(&file)
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| file.clone());
            add_row(
                &mut writer,
                &fields,
                table,
                &file,
                number,
                moment,
                severity,
                text,
                trace,
                resource,
                route,
                day,
                status,
            );
            built.rows += 1;
        }
    }
    writer.commit().context("committing the index")?;
    writer.wait_merging_threads().context("merging the segments")?;

    let _ = std::fs::remove_dir_all(out);
    std::fs::rename(&staging, out).context("publishing the index")?;
    built.bytes = size_of(out);
    Ok(built)
}

/// **Build the index of the hot tier** — the org's rows that are not sealed
/// yet ⇒ ⇒ — and the body is kept in it ⇒ ⇒ (there is no shard to fetch it
/// ⇒ ⇒ from) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn build_hot(conn: &Connection, alias: &str, out: &Path) -> Result<Built> {
    let (schema, fields) = schema(true);
    let mut built = Built::default();
    let staging = staging_dir(out);
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).context("making the staging directory")?;
    let index = Index::create_in_dir(&staging, schema).context("creating the index")?;
    register_tokenizer(&index)?;
    let mut writer = index.writer(WRITER_MEMORY).context("opening the writer")?;

    for table in SEARCHABLE {
        let sql = select_hot_sql(table, alias)?;
        let mut stmt = conn.prepare(&sql)?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next().context("reading a row")? {
            let moment: i64 = row.get(0)?;
            let severity: Option<i64> = row.get(1)?;
            let text: Option<String> = row.get(2)?;
            let trace: Option<String> = row.get(3)?;
            let resource: Option<String> = row.get(4)?;
            let route: Option<String> = row.get(5)?;
            let day: Option<String> = row.get(6)?;
            let status: Option<i64> = row.get(7)?;
            add_row(
                &mut writer,
                &fields,
                table,
                "",
                0,
                moment,
                severity,
                text,
                trace,
                resource,
                route,
                day,
                status,
            );
            built.rows += 1;
        }
    }
    writer.commit().context("committing the index")?;
    writer.wait_merging_threads().context("merging the segments")?;

    let _ = std::fs::remove_dir_all(out);
    std::fs::rename(&staging, out).context("publishing the index")?;
    built.bytes = size_of(out);
    Ok(built)
}

/// **How many bytes a directory holds.**
fn size_of(dir: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total += size_of(&path);
        } else if let Ok(meta) = entry.metadata() {
            total += meta.len();
        }
    }
    total
}

/// **One hit** — a row the index found, and where it is.
#[derive(Debug, Clone)]
pub struct Hit {
    /// **How well it matched.**
    pub score: f32,
    /// **The part it is in** — the directory's name.
    pub part: String,
    /// **What it is** — a log or a span.
    pub kind: Option<String>,
    /// **The file it is in** — the name, not the path.
    pub file: String,
    /// **The row's number in that file.**
    pub row: i64,
    /// **When it happened** — nanoseconds.
    pub moment: i64,
    /// **How bad it is.**
    pub severity: Option<i64>,
    /// **The span's status** — its own column.
    pub status: Option<i64>,
    /// **The route it went to.**
    pub route: Option<String>,
    /// **The resource it is about.**
    pub resource: Option<String>,
    /// **The chain it belongs to.**
    pub trace: Option<String>,
    /// **The day it is from.**
    pub day: Option<String>,
    /// **The body** — when the index keeps it.
    pub body: Option<String>,
    /// **When the index that found it was built** — seconds since the epoch.
    pub built_at: Option<i64>,
}

/// **Search the indexes of the parts** — one search per index, and the hits
/// of all of them together.
///
/// ⇒ ⇒ **The parts are searched one by one** ⇒ ⇒ — the hits are merged by
/// their score ⇒ ⇒ ⇒ (a search that covers many indexes at once is a later
/// thing) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn search(parts: &[(String, PathBuf)], query: &str, limit: usize) -> Result<Vec<Hit>> {
    let mut hits: Vec<Hit> = Vec::new();
    for (part, index_dir) in parts {
        if !index_dir.is_dir() {
            continue;
        }
        let Ok(index) = Index::open_in_dir(index_dir) else {
            tracing::warn!(index = %index_dir.display(), "the index could not be opened");
            continue;
        };
        // **The tokenizer is registered again** ⇒ ⇒ — the registry is not
        // ⇒ ⇒ written with the index ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        register_tokenizer(&index)?;
        let reader = index.reader().context("opening the reader")?;
        reader.reload().ok();
        let searcher = reader.searcher();
        let schema = index.schema();
        let fields = ["body", "route", "resource", "trace"]
            .iter()
            .filter_map(|name| schema.get_field(name).ok())
            .collect::<Vec<_>>();
        let parser = QueryParser::for_index(&index, fields);
        let parsed = match parser.parse_query(query) {
            Ok(parsed) => parsed,
            Err(error) => {
                // **A query that does not parse is the reader's mistake** ⇒
                // ⇒ ⇒ — and the answer says so ⇒ ⇒ ⇒.
                anyhow::bail!("the query does not parse: {error}");
            }
        };
        let found = searcher
            .search(&parsed, &TopDocs::with_limit(limit).order_by_score())
            .context("searching")?;
        // **When the index was built** ⇒ ⇒ — the manifest is beside it ⇒ ⇒
        // ⇒ ⇒ (the index's own directory is tantivy's) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
        let built = index_dir.parent().and_then(built_at);
        for (score, address) in found {
            let Ok(document) = searcher.doc::<TantivyDocument>(address) else {
                continue;
            };
            let text = |name: &str| -> Option<String> {
                let field = schema.get_field(name).ok()?;
                document
                    .get_first(field)
                    .and_then(|value| value.as_str())
                    .map(|value| value.to_string())
                    .filter(|value| !value.is_empty())
            };
            // **The number** ⇒ ⇒ — the moment is i64 and the severity is u64 ⇒
            // ⇒ ⇒ — and both are asked for the same way ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
            let number = |name: &str| -> Option<i64> {
                let field = schema.get_field(name).ok()?;
                let value = document.get_first(field)?;
                value
                    .as_i64()
                    .or_else(|| value.as_u64().map(|number| number as i64))
            };
            let place = text("place").unwrap_or_default();
            let mut split = place.splitn(2, '|');
            let file = split.next().unwrap_or_default().to_string();
            let row = split.next().and_then(|row| row.parse().ok()).unwrap_or(0);
            hits.push(Hit {
                score,
                part: part.clone(),
                kind: text("kind"),
                file,
                row,
                moment: number("moment").unwrap_or(0),
                severity: number("severity").filter(|value| *value > 0),
                status: number("status").filter(|value| *value > 0),
                route: text("route"),
                resource: text("resource"),
                trace: text("trace"),
                day: text("day"),
                body: text("body"),
                built_at: built,
            });
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.part.cmp(&b.part))
            .then_with(|| a.row.cmp(&b.row))
    });
    hits.truncate(limit);
    Ok(hits)
}

/// **The bodies of the hits** — fetched from the shards the index points at.
///
/// ⇒ ⇒ **The body is not in the index** ⇒ ⇒ — it is here ⇒ ⇒ ⇒.
pub fn bodies(
    conn: &Connection,
    part_dir: &Path,
    file: &str,
    rows: &[i64],
    kind: &str,
) -> Result<Vec<(i64, Option<String>)>> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let path = part_dir.join(file);
    let path = path.to_string_lossy().replace('\'', "''");
    let list = rows
        .iter()
        .map(|row| row.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    // **The text of the row** ⇒ ⇒ — a log's body and a span's name ⇒ ⇒ —
    // ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
    let column = match kind {
        "otel_span" => "name",
        _ => "body",
    };
    let sql = format!(
        "SELECT file_row_number, {column} FROM read_parquet('{path}', filename=true, file_row_number=True) \
         WHERE file_row_number IN ({list})"
    );
    let mut stmt = conn.prepare(&sql)?;
    let mut found = stmt.query([])?;
    let mut out = Vec::new();
    while let Some(row) = found.next()? {
        let number: i64 = row.get(0)?;
        let body: Option<String> = row.get(1)?;
        out.push((number, body));
    }
    Ok(out)
}

/// **The shards of a part that hold a table.**
fn shards_of(part_dir: &Path, table: &str) -> Vec<PathBuf> {
    let mut shards = Vec::new();
    let Ok(entries) = std::fs::read_dir(part_dir) else {
        return shards;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("parquet") {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with(&format!("{table}.")) {
            continue;
        }
        shards.push(path);
    }
    shards.sort();
    shards
}

/// **What the index was built from** — the shards it read ⇒ ⇒.
///
/// ⇒ ⇒ **The names, not the sizes** ⇒ ⇒ — a fold rewrites the shard and the
/// ⇒ ⇒ file changes its bytes ⇒ ⇒ ⇒ (the rows do not change) ⇒ ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
fn manifest_of(shards: &[PathBuf]) -> String {
    let mut names: Vec<String> = shards
        .iter()
        .map(|shard| shard.file_name().unwrap_or_default().to_string_lossy().to_string())
        .collect();
    names.sort();
    names.join("\n")
}

/// **When the index was built** — the reader is told ⇒ ⇒ (the index is a
/// snapshot ⇒ ⇒ ⇒).
fn stamp() -> String {
    format!("built_at={}", crate::service::db::now().and_utc().timestamp())
}

/// **When the index of a part was built** — the reader is told ⇒ ⇒ (the index
/// is a snapshot ⇒ ⇒ ⇒).
///
/// ⇒ ⇒ **The stamp is beside the manifest** ⇒ ⇒ — its own file ⇒ ⇒ ⇒ ⇒ ⇒
/// ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ (the manifest says what the index is of, and must not
/// ⇒ ⇒ change when it is not rebuilt ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒).
pub fn built_at(part_dir: &Path) -> Option<i64> {
    let stamp = std::fs::read_to_string(part_dir.join(STAMP)).ok()?;
    stamp.trim().strip_prefix("built_at=")?.parse().ok()
}

/// **Build the index of a part** — the one that lives beside its shards.
///
/// ⇒ ⇒ **The index is rebuilt when the part's shards change** ⇒ ⇒ — a late
/// row puts a shard of its own in the part ⇒ ⇒ — and the manifest says what
/// the index was built from ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn build_part(conn: &Connection, part_dir: &Path) -> Result<Option<Built>> {
    let mut shards = Vec::new();
    for table in SEARCHABLE {
        shards.extend(shards_of(part_dir, table));
    }
    if shards.is_empty() {
        return Ok(None);
    }
    let manifest = manifest_of(&shards);
    let marker = part_dir.join(MANIFEST);
    if let Ok(current) = std::fs::read_to_string(&marker) {
        if current == manifest {
            // **It is the same shards** ⇒ ⇒ — the index is still the truth
            // ⇒ ⇒ ⇒.
            return Ok(None);
        }
    }
    let built = build(conn, part_dir, &part_dir.join(DIR))?;
    std::fs::write(&marker, &manifest).context("writing the manifest")?;
    std::fs::write(part_dir.join(STAMP), stamp()).context("writing the stamp")?;
    Ok(Some(built))
}

/// **Rebuild the index of a part** — the whole of it ⇒ ⇒ — the old one goes
/// ⇒ ⇒ — and the new one is built from the shards ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒.
pub fn rebuild_part(conn: &Connection, part_dir: &Path) -> Result<Option<Built>> {
    drop_part(part_dir);
    build_part(conn, part_dir)
}

/// **Drop the index of a part** — it is derived ⇒ ⇒ — and the shards it read
/// are gone or changed ⇒ ⇒ ⇒.
pub fn drop_part(part_dir: &Path) {
    let index = part_dir.join(DIR);
    let _ = std::fs::remove_dir_all(&index);
    let _ = std::fs::remove_file(part_dir.join(MANIFEST));
    let _ = std::fs::remove_file(part_dir.join(STAMP));
}

/// **The indexes of the parts of a tree** — the parts that have one.
pub fn parts_of(tree_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut parts = Vec::new();
    let Ok(entries) = std::fs::read_dir(tree_dir) else {
        return parts;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let index = path.join(DIR);
        if !index.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        parts.push((name.to_string(), index));
    }
    parts.sort();
    parts
}
