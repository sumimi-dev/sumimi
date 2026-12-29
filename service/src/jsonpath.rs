//! A small path into a JSON document.
//!
//! Kuma's `jsonPath` knob names a value in the body — `$.status`,
//! `$.data.value` — and the operator says how that value is compared with the
//! expected one. This is the subset we understand: a path of names and
//! indexes, from the root of the document.
//!
//! **It is not JSONata.** Kuma's own paths are simple ones, and a path we
//! cannot read is a rule we cannot judge — which is said out loud, rather
//! than quietly ignored.

use serde_json::Value;

/// One step of a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// A name — `$.status` is the name `status`.
    Name(String),
    /// An index — `$.items[0]` is the index 0.
    Index(usize),
}

/// The steps of a path — `None` when the path is not one we can read.
fn steps(path: &str) -> Option<Vec<Step>> {
    let rest = path.trim().strip_prefix('$')?;
    let mut steps = Vec::new();
    let mut name = String::new();
    let mut chars = rest.chars().peekable();
    while let Some(character) = chars.next() {
        match character {
            '.' => {
                if !name.is_empty() {
                    steps.push(Step::Name(std::mem::take(&mut name)));
                }
            }
            '[' => {
                if !name.is_empty() {
                    steps.push(Step::Name(std::mem::take(&mut name)));
                }
                let mut index = String::new();
                for character in chars.by_ref() {
                    if character == ']' {
                        break;
                    }
                    index.push(character);
                }
                steps.push(Step::Index(index.trim().parse().ok()?));
            }
            character => name.push(character),
        }
    }
    if !name.is_empty() {
        steps.push(Step::Name(name));
    }
    Some(steps)
}

/// **The value at a path** — `None` when the path is not in the document.
pub fn lookup<'a>(document: &'a Value, path: &str) -> Option<&'a Value> {
    let steps = steps(path)?;
    let mut current = document;
    for step in steps {
        current = match step {
            Step::Name(name) => current.get(&name)?,
            Step::Index(index) => current.get(index)?,
        };
    }
    Some(current)
}

/// **The value as the text it is compared with.**
fn as_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// **Is the value at the path the expected one?**
///
/// The operator is Kuma's: `==` · `!=` · `>` · `>=` · `<` · `<=`.
///
/// `Err` means the rule cannot be judged — the body is not JSON, the operator
/// is one we do not know, or the value is not a number and the comparison
/// needs one.
pub fn compare(value: &Value, operator: &str, expected: &str) -> Result<bool, String> {
    match operator.trim() {
        "==" => Ok(as_text(value) == expected),
        "!=" => Ok(as_text(value) != expected),
        ">" | ">=" | "<" | "<=" => {
            let Some(left) = value.as_f64() else {
                return Err(format!(
                    "the value at the path is {}, and it is not a number",
                    as_text(value)
                ));
            };
            let Ok(right) = expected.trim().parse::<f64>() else {
                return Err(format!("{expected} is not a number"));
            };
            Ok(match operator.trim() {
                ">" => left > right,
                ">=" => left >= right,
                "<" => left < right,
                _ => left <= right,
            })
        }
        other => Err(format!("{other} is not an operator we know")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Value {
        serde_json::json!({
            "status": "ok",
            "count": 12,
            "data": { "value": 3, "items": [{ "name": "a" }, { "name": "b" }] }
        })
    }

    #[test]
    fn a_path_finds_a_value() {
        let document = document();
        assert_eq!(lookup(&document, "$.status"), Some(&Value::from("ok")));
        assert_eq!(lookup(&document, "$.count"), Some(&Value::from(12)));
        assert_eq!(
            lookup(&document, "$.data.value"),
            Some(&Value::from(3))
        );
        assert_eq!(
            lookup(&document, "$.data.items[1].name"),
            Some(&Value::from("b"))
        );
    }

    #[test]
    fn a_path_that_is_not_there_is_none() {
        let document = document();
        assert_eq!(lookup(&document, "$.missing"), None);
        assert_eq!(lookup(&document, "$.data.items[9].name"), None);
        assert_eq!(lookup(&document, "status"), None, "a path starts with $");
    }

    #[test]
    fn the_comparison_is_the_operators() {
        let document = document();
        let status = lookup(&document, "$.status").unwrap();
        let count = lookup(&document, "$.count").unwrap();
        assert!(compare(status, "==", "ok").unwrap());
        assert!(!compare(status, "==", "bad").unwrap());
        assert!(compare(status, "!=", "bad").unwrap());
        assert!(compare(count, ">", "10").unwrap());
        assert!(compare(count, ">=", "12").unwrap());
        assert!(compare(count, "<", "20").unwrap());
        assert!(compare(count, "<=", "12").unwrap());
    }

    #[test]
    fn a_rule_that_cannot_be_judged_says_so() {
        let document = document();
        let status = lookup(&document, "$.status").unwrap();
        assert!(
            compare(status, "~~", "ok").is_err(),
            "an operator we do not know"
        );
        assert!(
            compare(status, ">", "3").is_err(),
            "a number compared with a word"
        );
    }
}
