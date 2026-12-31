//! **The filter language** — a conjunction of `key op value`.
//!
//! **It is small on purpose** ⇒ ⇒ — the reader wants to say
//! `http.status_code >= 500 and http.route = /checkout` ⇒ ⇒ ⇒ — and every
//! word of it has to mean the same thing in four engines ⇒ ⇒ ⇒.
//!
//! **The three rules** ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒ ⇒:
//!
//! ① **Only `and`** ⇒ ⇒ — a conjunction and nothing else ⇒ ⇒ ⇒.
//! ② **The value's type says which map it is in** ⇒ ⇒ — a number is in the
//! number map and a text in the text map ⇒ ⇒ ⇒ — and that is where the
//! ingest puts them ⇒ ⇒ ⇒ ⇒ (see [`crate::service::otel::Attributes`]) ⇒ ⇒ ⇒.
//! ③ **The key is a name** ⇒ ⇒ — it goes into the statement as a literal
//! ⇒ ⇒ — so it is checked before it gets there ⇒ ⇒ ⇒ (see
//! [`crate::service::otel::is_attribute_key`]) ⇒ ⇒ ⇒.
//!
//! **The operators** ⇒ ⇒ — `=` `!=` `>` `<` `>=` `<=` and `~` (the text has
//! it in it) ⇒ ⇒ ⇒.
//!
//! **A text is not ordered** ⇒ ⇒ — the numbers are the ones that are ordered
//! ⇒ ⇒ ⇒ — and `~` is a text's own ⇒ ⇒ ⇒.

use crate::service::query::{Dialect, Param};

// ---------------------------------------------------------------- the list --

/// **The signal a read is about** — the list of attributes is a list per
/// signal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Signal {
    /// The log records.
    Logs,
    /// The spans.
    Traces,
    /// The metric points.
    Metrics,
    /// The profiles.
    Profiles,
}

impl Signal {
    /// **The name the reader calls it by** — the API's own word.
    pub fn name(self) -> &'static str {
        match self {
            Signal::Logs => "logs",
            Signal::Traces => "spans",
            Signal::Metrics => "metrics",
            Signal::Profiles => "profiles",
        }
    }
}

/// **The attributes that may be grouped by** — a list per signal, and the
/// map each one is in.
///
/// ⇒ ⇒ **The facet is only over these** ⇒ ⇒ — Loki has fifteen labels and
/// no more ⇒ ⇒ ⇒ — and the discipline is the point ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **A white list is not a fence** ⇒ ⇒ — any attribute may be
/// **filtered** ⇒ ⇒ ⇒ — and only these may be **grouped** ⇒ ⇒ ⇒ — because
/// a group is a set of groups the reader has to look at, and there cannot
/// be many of them ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **Both spellings of a name are in the list** ⇒ ⇒ — `http.method` is
/// what the old conventions say and `http.request.method` is what the new
/// ones say ⇒ ⇒ ⇒ — and the reader should not have to know which one the
/// producer used ⇒ ⇒ ⇒.
///
/// ⇒ ⇒ **The map is part of the name** ⇒ ⇒ — the facet groups by the value
/// of the attribute ⇒ ⇒ ⇒ — and the value is in the text map or the number
/// map ⇒ ⇒ ⇒ — and the list says which ⇒ ⇒ ⇒.
pub struct Whitelist {
    /// The attributes whose values are texts.
    pub text: Vec<&'static str>,
    /// The attributes whose values are numbers.
    pub number: Vec<&'static str>,
}

/// **The HTTP attributes** — the ones the web's own traces carry.
pub const HTTP_TEXT: &[&str] = &[
    "http.method",
    "http.request.method",
    "http.route",
    "http.scheme",
    "http.host",
    "http.target",
    "url.path",
    "url.full",
    "server.address",
    "network.protocol.version",
];

/// **The HTTP attributes that are numbers** — the status and the port.
pub const HTTP_NUMBER: &[&str] = &[
    "http.status_code",
    "http.response.status_code",
    "server.port",
];

/// **The Kubernetes attributes** — the pod, the namespace, the node.
pub const K8S: &[&str] = &[
    "k8s.pod.name",
    "k8s.pod.uid",
    "k8s.namespace.name",
    "k8s.node.name",
    "k8s.deployment.name",
    "k8s.replicaset.name",
    "k8s.container.name",
    "k8s.cluster.name",
];

/// **The service and the machine** — who the record is about.
pub const SERVICE_TEXT: &[&str] = &[
    "service.name",
    "service.namespace",
    "service.instance.id",
    "service.version",
    "deployment.environment",
    "deployment.environment.name",
    "host.name",
    "host.id",
    "os.type",
    "process.runtime.name",
];

/// **The service and the machine that are numbers** — the process's id.
pub const SERVICE_NUMBER: &[&str] = &["process.pid"];

/// **The general ones** — the ones every signal has.
pub const GENERAL: &[&str] = &[
    "trace_id",
    "span_id",
    "severity_text",
    "exception.type",
    "exception.message",
    "error.type",
    "db.system",
    "db.operation",
    "messaging.system",
    "rpc.method",
    "rpc.service",
    "net.peer.name",
];

/// **The list of one signal** — the attributes that may be grouped by.
pub fn whitelist(signal: Signal) -> Whitelist {
    let mut text: Vec<&'static str> = Vec::new();
    let mut number: Vec<&'static str> = Vec::new();
    text.extend_from_slice(HTTP_TEXT);
    number.extend_from_slice(HTTP_NUMBER);
    text.extend_from_slice(K8S);
    text.extend_from_slice(SERVICE_TEXT);
    number.extend_from_slice(SERVICE_NUMBER);
    match signal {
        // **The logs have the event's own name** ⇒ ⇒ — it is the standard's
        // only clue about how the events are grouped ⇒ ⇒ ⇒ — and it is a
        // field of the record ⇒ ⇒ ⇒ (not an attribute) ⇒ ⇒ ⇒.
        Signal::Logs => {
            text.extend_from_slice(GENERAL);
        }
        // **The spans have the span's own kind** ⇒ ⇒ — and the rpc's
        // service ⇒ ⇒ ⇒.
        Signal::Traces => {
            text.extend_from_slice(GENERAL);
            text.push("span.kind");
            text.push("span.name");
        }
        // **The metrics have the metric's own name** ⇒ ⇒ — and the server
        // that answered ⇒ ⇒ ⇒.
        Signal::Metrics => {
            text.extend_from_slice(GENERAL);
            text.push("metric.name");
            text.push("http.flavor");
        }
        // **The profiles have the process's own kind** ⇒ ⇒.
        Signal::Profiles => {
            text.push("profile.type");
            text.push("process.executable.name");
        }
    }
    text.sort_unstable();
    text.dedup();
    number.sort_unstable();
    number.dedup();
    Whitelist { text, number }
}

/// **Is this attribute one that may be grouped by?**
pub fn is_whitelisted(signal: Signal, key: &str) -> bool {
    let list = whitelist(signal);
    list.text.contains(&key) || list.number.contains(&key)
}

/// **The field of the record that carries this name** ⇒ ⇒ — and there is one
/// ⇒ ⇒ ⇒ — the event's name ⇒ ⇒ ⇒ — because the standard gives the log
/// record a field of its own for it ⇒ ⇒ ⇒ — and it is not an attribute ⇒ ⇒
/// ⇒.
///
/// ⇒ ⇒ **It is the column the value is read from** ⇒ ⇒ — so the facet and
/// the filter read it like a column ⇒ ⇒ ⇒ — and the name the reader types
/// is the field's own name ⇒ ⇒ ⇒.
pub fn column_of(signal: Signal, key: &str) -> Option<&'static str> {
    match (signal, key) {
        (Signal::Logs, "event_name") => Some("event_name"),
        _ => None,
    }
}

/// **The fields of the record** ⇒ ⇒ — the ones the reader may group by ⇒ ⇒
/// ⇒ — and there is one ⇒ ⇒ ⇒ — the event's name ⇒ ⇒ ⇒.
pub fn fields_of(signal: Signal) -> Vec<&'static str> {
    match signal {
        Signal::Logs => vec!["event_name"],
        _ => Vec::new(),
    }
}

/// **Which map is this attribute's value in?**
///
/// ⇒ ⇒ **The list says** ⇒ ⇒ — a text attribute is in the text map and a
/// number in the number map ⇒ ⇒ ⇒ — and nothing else is in the list ⇒ ⇒
/// ⇒.
pub fn map_of(signal: Signal, key: &str) -> Option<&'static str> {
    let list = whitelist(signal);
    if list.text.contains(&key) {
        Some("attrs_string")
    } else if list.number.contains(&key) {
        Some("attrs_number")
    } else {
        None
    }
}

// ------------------------------------------------------------- the filter --

/// **The operator of a number.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `>`
    Gt,
    /// `<`
    Lt,
    /// `>=`
    Ge,
    /// `<=`
    Le,
}

impl NumberOp {
    /// **How it is spelled** — the reader's own spelling.
    pub fn spelling(self) -> &'static str {
        match self {
            NumberOp::Eq => "=",
            NumberOp::Ne => "!=",
            NumberOp::Gt => ">",
            NumberOp::Lt => "<",
            NumberOp::Ge => ">=",
            NumberOp::Le => "<=",
        }
    }
}

/// **The operator of a text.**
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextOp {
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// `~` — the text has it in it.
    Contains,
}

impl TextOp {
    /// **How it is spelled** — the reader's own spelling.
    pub fn spelling(self) -> &'static str {
        match self {
            TextOp::Eq => "=",
            TextOp::Ne => "!=",
            TextOp::Contains => "~",
        }
    }
}

/// **One condition.**
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    /// **A number compared with a number** — the number map.
    Number {
        /// The attribute's name.
        key: String,
        /// **The expression the value is read with** ⇒ ⇒ — the map of the
        /// table the condition is about ⇒ ⇒ ⇒ — or a column of its own ⇒
        /// ⇒ ⇒.
        expr: String,
        /// The operator.
        op: NumberOp,
        /// The number.
        value: f64,
    },
    /// **A text compared with a text** — the text map.
    Text {
        /// The attribute's name.
        key: String,
        /// **The expression the value is read with** ⇒ ⇒ — the map of the
        /// table the condition is about ⇒ ⇒ ⇒ — or a column of its own ⇒
        /// ⇒ ⇒.
        expr: String,
        /// The operator.
        op: TextOp,
        /// The text.
        value: String,
    },
}

impl Condition {
    /// **The attribute's name** — the one both kinds have.
    pub fn key(&self) -> &str {
        match self {
            Condition::Number { key, .. } => key,
            Condition::Text { key, .. } => key,
        }
    }

    /// **The same condition, over another expression** ⇒ ⇒ — the one the
    /// statement is about ⇒ ⇒ ⇒.
    pub fn with_expr(&self, expr: &str) -> Condition {
        match self {
            Condition::Number { key, op, value, .. } => Condition::Number {
                key: key.clone(),
                expr: expr.to_string(),
                op: *op,
                value: *value,
            },
            Condition::Text { key, op, value, .. } => Condition::Text {
                key: key.clone(),
                expr: expr.to_string(),
                op: *op,
                value: value.clone(),
            },
        }
    }
}

/// **The conditions of a filter** — the reader's words, read.
///
/// **The text is read once** ⇒ ⇒ — and the caller keeps the conditions
/// ⇒ ⇒ ⇒ — because the same conditions are used by the page of records and
/// by the counts of the facet ⇒ ⇒ ⇒.
pub fn parse(input: &str) -> Result<Vec<Condition>, String> {
    let tokens = tokens(input)?;
    let mut out: Vec<Condition> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        // **The key** ⇒ ⇒ — a name and nothing else ⇒ ⇒ ⇒.
        let key = match &tokens[at] {
            Token::Word(word) => word.clone(),
            Token::Quoted(_) => {
                return Err("the attribute's name is not a name".to_string());
            }
        };
        if !crate::service::otel::is_attribute_key(&key) {
            return Err(format!("the attribute's name `{key}` is not a name"));
        }
        at += 1;
        // **The operator** ⇒ ⇒ — one of the seven ⇒ ⇒ ⇒.
        let spelling = match tokens.get(at) {
            Some(Token::Word(word)) => word.clone(),
            _ => return Err("the filter wants `key op value`".to_string()),
        };
        at += 1;
        // **The value** ⇒ ⇒ — a number or a text ⇒ ⇒ ⇒.
        let value = match tokens.get(at) {
            Some(Token::Word(word)) => Value::of(word),
            Some(Token::Quoted(text)) => Value::Text(text.clone()),
            None => return Err("the filter wants `key op value`".to_string()),
        };
        at += 1;
        out.push(build(&key, &spelling, value)?);
        // **The conditions are joined with `and`** ⇒ ⇒ — and nothing else
        // ⇒ ⇒ ⇒.
        if at >= tokens.len() {
            break;
        }
        match &tokens[at] {
            Token::Word(word) if word.eq_ignore_ascii_case("and") => at += 1,
            _ => return Err("the conditions are joined with `and`".to_string()),
        }
    }
    Ok(out)
}

/// **One condition of a pair** — the key, the operator and the value.
fn build(key: &str, spelling: &str, value: Value) -> Result<Condition, String> {
    match value {
        Value::Number(number) => {
            let op = match spelling {
                "=" => NumberOp::Eq,
                "!=" => NumberOp::Ne,
                ">" => NumberOp::Gt,
                "<" => NumberOp::Lt,
                ">=" => NumberOp::Ge,
                "<=" => NumberOp::Le,
                "~" => return Err("`~` is for a text".to_string()),
                other => return Err(format!("`{other}` is not an operator")),
            };
            Ok(Condition::Number {
                key: key.to_string(),
                expr: String::new(),
                op,
                value: number,
            })
        }
        Value::Text(text) => {
            let op = match spelling {
                "=" => TextOp::Eq,
                "!=" => TextOp::Ne,
                "~" => TextOp::Contains,
                ">" | "<" | ">=" | "<=" => {
                    return Err("a text is not ordered — the numbers are".to_string())
                }
                other => return Err(format!("`{other}` is not an operator")),
            };
            Ok(Condition::Text {
                key: key.to_string(),
                expr: String::new(),
                op,
                value: text,
            })
        }
    }
}

/// **The value of a condition** — a number or a text.
enum Value {
    /// A number.
    Number(f64),
    /// A text.
    Text(String),
}

impl Value {
    /// **The value of a word** — a number when it is one, a text otherwise.
    ///
    /// **A word that only looks like a number is a number** ⇒ ⇒ — `500` is
    /// the number five hundred ⇒ ⇒ ⇒ — and a quoted one is always a text
    /// ⇒ ⇒ ⇒ (`"500"` is the text five hundred) ⇒ ⇒ ⇒.
    fn of(word: &str) -> Value {
        match number_of(word) {
            Some(number) => Value::Number(number),
            None => Value::Text(word.to_string()),
        }
    }
}

/// **Is this word a number?**
///
/// **The words that are not numbers** ⇒ ⇒ — `inf` and `nan` are numbers to
/// Rust and not to a reader ⇒ ⇒ ⇒ — so they are spelled out here ⇒ ⇒ ⇒.
fn number_of(word: &str) -> Option<f64> {
    if word.is_empty() {
        return None;
    }
    if !word
        .chars()
        .all(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '+' || c == 'e' || c == 'E')
    {
        return None;
    }
    let number: f64 = word.parse().ok()?;
    if number.is_finite() {
        Some(number)
    } else {
        None
    }
}

/// **The tokens of a filter** — the words and the quoted texts.
#[derive(Debug, Clone, PartialEq)]
enum Token {
    /// A bare word.
    Word(String),
    /// A quoted text — the quotes are gone.
    Quoted(String),
}

/// **The tokens of a filter** — the spaces are the separators, and a quoted
/// text may hold spaces.
///
/// **A quote that is not closed is an error** ⇒ ⇒ — the reader's filter is
/// then not what they meant ⇒ ⇒ ⇒.
fn tokens(input: &str) -> Result<Vec<Token>, String> {
    let mut out: Vec<Token> = Vec::new();
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch.is_whitespace() {
            continue;
        }
        if ch == '"' || ch == '\'' {
            let quote = ch;
            let mut text = String::new();
            let mut closed = false;
            for ch in chars.by_ref() {
                if ch == quote {
                    closed = true;
                    break;
                }
                text.push(ch);
            }
            if !closed {
                return Err("a quoted text has no closing quote".to_string());
            }
            out.push(Token::Quoted(text));
            continue;
        }
        let mut word = String::new();
        word.push(ch);
        while let Some(next) = chars.peek() {
            if next.is_whitespace() {
                break;
            }
            word.push(*next);
            chars.next();
        }
        out.push(Token::Word(word));
    }
    Ok(out)
}

// --------------------------------------------------------------- the query --

/// **The conditions, as the engine reads them**.
///
/// **The values are bound** ⇒ ⇒ — the key is the only thing that goes into
/// the statement as a literal ⇒ ⇒ — and it is checked before it gets there
/// ⇒ ⇒ ⇒.
pub fn clause(
    conditions: &[Condition],
    dialect: &dyn Dialect,
    values: &mut Vec<Param>,
) -> Option<String> {
    if conditions.is_empty() {
        return None;
    }
    let mut parts: Vec<String> = Vec::with_capacity(conditions.len());
    for condition in conditions {
        parts.push(one(condition, dialect, values));
    }
    Some(parts.join(" AND "))
}

/// **One condition, as the engine reads it.**
fn one(condition: &Condition, dialect: &dyn Dialect, values: &mut Vec<Param>) -> String {
    match condition {
        Condition::Number { expr, op, value, .. } => {
            let placeholder = dialect.placeholder(values.len() + 1);
            values.push(Param::Float(*value));
            format!("{expr} {} {placeholder}", op.spelling())
        }
        Condition::Text { expr, op, value, .. } => {
            let placeholder = dialect.placeholder(values.len() + 1);
            values.push(Param::Text(value.clone()));
            match op {
                // **The text is searched in** ⇒ ⇒ — and the expression says
                // where ⇒ ⇒ ⇒.
                TextOp::Contains => dialect.contains_text(expr, &placeholder),
                TextOp::Eq | TextOp::Ne => {
                    format!("{expr} {} {placeholder}", op.spelling())
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// **The conditions of a filter** — the pairs.
    fn pairs(conditions: &[Condition]) -> Vec<(String, String, String)> {
        conditions
            .iter()
            .map(|condition| match condition {
                Condition::Number { key, op, value, .. } => {
                    (key.clone(), op.spelling().to_string(), value.to_string())
                }
                Condition::Text { key, op, value, .. } => {
                    (key.clone(), op.spelling().to_string(), value.clone())
                }
            })
            .collect()
    }

    #[test]
    fn one_condition_is_read() {
        let conditions = parse("http.status_code >= 500").unwrap();
        assert_eq!(
            pairs(&conditions),
            vec![(
                "http.status_code".to_string(),
                ">=".to_string(),
                "500".to_string()
            )]
        );
    }

    #[test]
    fn the_conditions_are_joined_with_and() {
        let conditions =
            parse("http.status_code >= 500 and http.route = /checkout").unwrap();
        assert_eq!(
            pairs(&conditions),
            vec![
                (
                    "http.status_code".to_string(),
                    ">=".to_string(),
                    "500".to_string()
                ),
                ("http.route".to_string(), "=".to_string(), "/checkout".to_string())
            ]
        );
    }

    #[test]
    fn a_quoted_text_is_a_text_and_a_bare_number_is_a_number() {
        let conditions = parse("code = \"500\"").unwrap();
        assert_eq!(
            pairs(&conditions),
            vec![("code".to_string(), "=".to_string(), "500".to_string())]
        );
        assert!(matches!(conditions[0], Condition::Text { .. }));
        let conditions = parse("code = 500").unwrap();
        assert!(matches!(conditions[0], Condition::Number { .. }));
    }

    #[test]
    fn a_quoted_text_may_hold_spaces() {
        let conditions = parse("message = \"the disk is full\"").unwrap();
        assert_eq!(
            pairs(&conditions),
            vec![(
                "message".to_string(),
                "=".to_string(),
                "the disk is full".to_string()
            )]
        );
    }

    #[test]
    fn a_text_is_not_ordered() {
        let error = parse("route > /checkout").unwrap_err();
        assert!(error.contains("not ordered"), "{error}");
    }

    #[test]
    fn the_name_must_be_a_name() {
        let error = parse("http.status;drop = 500").unwrap_err();
        assert!(error.contains("is not a name"), "{error}");
        let error = parse("http status = 500").unwrap_err();
        assert!(error.contains("is not an operator"), "{error}");
    }

    #[test]
    fn the_conditions_must_be_joined_with_and() {
        let error = parse("a = 1 b = 2").unwrap_err();
        assert!(error.contains("joined with `and`"), "{error}");
    }

    #[test]
    fn an_operator_is_one_of_the_seven() {
        let error = parse("a <> 1").unwrap_err();
        assert!(error.contains("is not an operator"), "{error}");
        let error = parse("a ~ 1").unwrap_err();
        assert!(error.contains("`~` is for a text"), "{error}");
    }

    #[test]
    fn an_unclosed_quote_is_an_error() {
        let error = parse("a = \"open").unwrap_err();
        assert!(error.contains("closing quote"), "{error}");
    }

    #[test]
    fn an_empty_filter_has_no_conditions() {
        assert!(parse("").unwrap().is_empty());
        assert!(parse("   ").unwrap().is_empty());
    }

    #[test]
    fn the_whitelist_has_both_spellings_of_a_name() {
        let logs = whitelist(Signal::Logs);
        assert!(logs.text.contains(&"http.method"));
        assert!(logs.text.contains(&"http.request.method"));
        assert!(logs.text.contains(&"k8s.pod.name"));
        assert!(logs.text.contains(&"service.name"));
        assert!(is_whitelisted(Signal::Logs, "service.name"));
        assert!(!is_whitelisted(Signal::Logs, "my.own.thing"));
    }

    #[test]
    fn the_whitelist_of_a_signal_is_its_own() {
        let logs = whitelist(Signal::Logs);
        let metrics = whitelist(Signal::Metrics);
        assert!(logs.text.contains(&"severity_text"));
        assert!(!metrics.text.contains(&"event.name"));
        assert!(metrics.text.contains(&"metric.name"));
    }

    #[test]
    fn the_event_s_name_is_a_field_and_not_an_attribute() {
        assert_eq!(column_of(Signal::Logs, "event_name"), Some("event_name"));
        assert_eq!(column_of(Signal::Traces, "event_name"), None);
        assert_eq!(column_of(Signal::Logs, "http.route"), None);
    }

    #[test]
    fn the_list_says_which_map_the_value_is_in() {
        assert_eq!(map_of(Signal::Logs, "http.route"), Some("attrs_string"));
        assert_eq!(
            map_of(Signal::Logs, "http.status_code"),
            Some("attrs_number")
        );
        assert_eq!(map_of(Signal::Logs, "my.own.thing"), None);
    }
}
