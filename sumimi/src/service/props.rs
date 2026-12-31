//! The properties of an event — **three maps**.
//!
//! The properties of an event are **in its row**: three map columns, one per
//! type of value ([`crate::service::schema::Kind::Map`]). The key and the value are in
//! one place, and the value keeps its type — a number can be compared as a
//! number, a date as a date.
//!
//! **This module is the one place that knows how a property is split, how two
//! properties of the same key are reconciled, and in what order they come
//! back.** Every engine asks it; no engine decides it. That is the same rule
//! the columns follow (see [`crate::service::schema`]): the shape is written down
//! once, and each engine only says how it spells it.
//!
//! # The rules
//!
//! * **The same key twice: the later one wins.** The key moves to the map its
//!   value belongs to, so a key that said a number and then said text is one
//!   property — a text one.
//! * **The order is the order of the keys.** A map has no order of its own,
//!   and the engines do not keep one (a JSON object has no order either), so
//!   the order is imposed here — where it can be **the same for every
//!   engine**. A report that lists the properties of an event answers the
//!   same in all of them.
//! * **An empty map is not written.** The column is **NULL**, not an empty
//!   map: an empty map costs a third of the write time (measured on a
//!   million events: 13.17 s against 8.81 s).

use chrono::NaiveDateTime;

use crate::service::models::{Property, PropertyValue};

/// **The text of a date** — the format the API serves its timestamps in.
///
/// The engines that keep a map as text (SQLite, PostgreSQL) write the date
/// this way, and read it back this way.
pub const DATE_FORMAT: &str = "%Y-%m-%dT%H:%M:%S%.f";

/// **The column of the text properties.**
pub const STRING: &str = "props_string";

/// **The column of the numeric properties.**
pub const NUMBER: &str = "props_number";

/// **The column of the date properties.**
pub const DATE: &str = "props_date";

/// **The column of the flag** — the row's properties: which level they are at.
///
/// **The values**: [`LEVEL_NONE`] · [`LEVEL_EVENT`] · [`LEVEL_SESSION`] ·
/// [`LEVEL_VISIT`].
///
/// **The name is still true**: a row has properties exactly when the value is
/// not zero — and the level is only known after that.
///
/// **Why a number and not a flag**: one small column answers two questions
/// ("does this row have properties" and "at which level"), and a filter on a
/// small domain can skip the row groups that cannot match. Packing the level
/// into the bits of another column instead would turn the filter into a bit
/// test — 38% slower, and the row groups could not be skipped (measured:
/// mneme#261).
pub const FLAG: &str = "has_props";

/// **The column of the mask** — the site's own acceleration bits.
///
/// **It is empty for now** (0 on every row). **It is here from the start**:
/// a column added later is NULL in the shards that are already written, and
/// `NULL & 8` is NULL, not 0 — the bit test would drop the old rows from the
/// answer.
pub const MASK: &str = "props_mask";

/// **The row has no properties.**
pub const LEVEL_NONE: i64 = 0;

/// **The row's properties are the event's.**
pub const LEVEL_EVENT: i64 = 1;

/// **The row's properties are the session's.**
pub const LEVEL_SESSION: i64 = 2;

/// **The row's properties are the visit's.**
pub const LEVEL_VISIT: i64 = 3;

/// **The three maps of one event** — the properties, split by the type of
/// their value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Props {
    /// The text properties.
    pub string: Vec<(String, String)>,
    /// The numeric properties.
    pub number: Vec<(String, f64)>,
    /// The date properties.
    pub date: Vec<(String, NaiveDateTime)>,
}

impl Props {
    /// **The properties of an event, in three maps.**
    ///
    /// **The same key twice: the later one wins** (see the module's rules).
    pub fn of(properties: &[Property]) -> Props {
        let mut out = Props::default();
        for property in properties {
            out.put(property.key.clone(), &property.value);
        }
        out.sort();
        out
    }

    /// Put one property in — the later one wins.
    fn put(&mut self, key: String, value: &PropertyValue) {
        // The key leaves the map it was in: a key that says a number now and
        // text later is **one** property, and it is the later one.
        self.string.retain(|(other, _)| *other != key);
        self.number.retain(|(other, _)| *other != key);
        self.date.retain(|(other, _)| *other != key);
        match value {
            PropertyValue::Text(text) => self.string.push((key, text.clone())),
            PropertyValue::Number(number) => self.number.push((key, *number)),
            PropertyValue::Date(moment) => self.date.push((key, *moment)),
        }
    }

    /// The keys of each map, in order.
    fn sort(&mut self) {
        self.string.sort_by(|a, b| a.0.cmp(&b.0));
        self.number.sort_by(|a, b| a.0.cmp(&b.0));
        self.date.sort_by(|a, b| a.0.cmp(&b.0));
    }

    /// Does the event have a property at all?
    pub fn is_empty(&self) -> bool {
        self.string.is_empty() && self.number.is_empty() && self.date.is_empty()
    }

    /// **The properties back** — the read path's answer.
    ///
    /// **In the order of the keys**, whichever map they came from.
    pub fn properties(&self) -> Vec<Property> {
        let mut out: Vec<Property> = Vec::with_capacity(
            self.string.len() + self.number.len() + self.date.len(),
        );
        for (key, value) in &self.string {
            out.push(Property {
                key: key.clone(),
                value: PropertyValue::Text(value.clone()),
            });
        }
        for (key, value) in &self.number {
            out.push(Property {
                key: key.clone(),
                value: PropertyValue::Number(*value),
            });
        }
        for (key, value) in &self.date {
            out.push(Property {
                key: key.clone(),
                value: PropertyValue::Date(*value),
            });
        }
        out.sort_by(|a, b| a.key.cmp(&b.key));
        out
    }

    /// **The text map as a JSON object** — `None` when it is empty.
    ///
    /// For the engines that keep a map as text (SQLite, PostgreSQL).
    pub fn string_json(&self) -> Option<String> {
        if self.string.is_empty() {
            return None;
        }
        let mut map = serde_json::Map::new();
        for (key, value) in &self.string {
            map.insert(key.clone(), serde_json::Value::String(value.clone()));
        }
        Some(serde_json::Value::Object(map).to_string())
    }

    /// **The number map as a JSON object** — `None` when it is empty.
    pub fn number_json(&self) -> Option<String> {
        if self.number.is_empty() {
            return None;
        }
        let mut map = serde_json::Map::new();
        for (key, value) in &self.number {
            map.insert(key.clone(), serde_json::Value::from(*value));
        }
        Some(serde_json::Value::Object(map).to_string())
    }

    /// **The date map as a JSON object** — `None` when it is empty.
    ///
    /// **The date is a string** — the same text the API serves its timestamps
    /// in (see [`DATE_FORMAT`]).
    pub fn date_json(&self) -> Option<String> {
        if self.date.is_empty() {
            return None;
        }
        let mut map = serde_json::Map::new();
        for (key, value) in &self.date {
            map.insert(
                key.clone(),
                serde_json::Value::String(value.format(DATE_FORMAT).to_string()),
            );
        }
        Some(serde_json::Value::Object(map).to_string())
    }
}

/// **A JSON object read as a map of text** — the engines that keep a map as
/// text.
///
/// A value that is not text is skipped: the column holds one kind of value,
/// so anything else is not a property of ours.
pub fn json_text(text: &str) -> Vec<(String, String)> {
    value_text(&parse(text))
}

/// **A JSON object read as a map of numbers**.
pub fn json_number(text: &str) -> Vec<(String, f64)> {
    value_number(&parse(text))
}

/// **A JSON object read as a map of dates**.
///
/// **The date is a string** (see [`DATE_FORMAT`]); a string that is not a
/// date is skipped.
pub fn json_date(text: &str) -> Vec<(String, NaiveDateTime)> {
    value_date(&parse(text))
}

/// **A JSON value read as a map of text** — for the engines that hand the
/// map over as a value and not as text (PostgreSQL's JSONB).
pub fn value_text(value: &serde_json::Value) -> Vec<(String, String)> {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .filter_map(|(key, value)| match value {
                serde_json::Value::String(text) => Some((key.clone(), text.clone())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// **A JSON value read as a map of numbers**.
pub fn value_number(value: &serde_json::Value) -> Vec<(String, f64)> {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .filter_map(|(key, value)| match value {
                serde_json::Value::Number(number) => number.as_f64().map(|number| (key.clone(), number)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// **A JSON value read as a map of dates**.
pub fn value_date(value: &serde_json::Value) -> Vec<(String, NaiveDateTime)> {
    match value {
        serde_json::Value::Object(map) => map
            .iter()
            .filter_map(|(key, value)| match value {
                serde_json::Value::String(text) => NaiveDateTime::parse_from_str(text, DATE_FORMAT)
                    .ok()
                    .map(|moment| (key.clone(), moment)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// **A JSON object, as it is.**
fn parse(text: &str) -> serde_json::Value {
    serde_json::from_str::<serde_json::Value>(text).unwrap_or(serde_json::Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn property(key: &str, value: PropertyValue) -> Property {
        Property {
            key: key.to_string(),
            value,
        }
    }

    #[test]
    fn the_properties_are_split_by_the_type_of_their_value() {
        let props = Props::of(&[
            property("plan", PropertyValue::Text("pro".to_string())),
            property("seats", PropertyValue::Number(3.0)),
            property(
                "signed",
                PropertyValue::Date(chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap().naive_utc()),
            ),
        ]);
        assert_eq!(props.string, vec![("plan".to_string(), "pro".to_string())]);
        assert_eq!(props.number, vec![("seats".to_string(), 3.0)]);
        assert_eq!(props.date.len(), 1);
    }

    #[test]
    fn the_later_property_wins() {
        let props = Props::of(&[
            property("seats", PropertyValue::Number(3.0)),
            property("seats", PropertyValue::Text("three".to_string())),
        ]);
        // The key is **one** property, and it is the later one — so it is in
        // the map of the later value.
        assert!(props.number.is_empty());
        assert_eq!(props.string, vec![("seats".to_string(), "three".to_string())]);
    }

    #[test]
    fn the_properties_come_back_in_the_order_of_their_keys() {
        let props = Props::of(&[
            property("zebra", PropertyValue::Text("z".to_string())),
            property("apple", PropertyValue::Number(1.0)),
            property("mango", PropertyValue::Text("m".to_string())),
        ]);
        let keys: Vec<String> = props
            .properties()
            .into_iter()
            .map(|property| property.key)
            .collect();
        assert_eq!(keys, vec!["apple", "mango", "zebra"]);
    }

    #[test]
    fn an_empty_map_is_not_written() {
        let props = Props::default();
        assert!(props.is_empty());
        assert!(props.string_json().is_none());
        assert!(props.number_json().is_none());
        assert!(props.date_json().is_none());
    }

    #[test]
    fn a_map_survives_the_json() {
        let props = Props::of(&[
            property("plan", PropertyValue::Text("pro".to_string())),
            property("seats", PropertyValue::Number(3.0)),
        ]);
        let text = props.string_json().unwrap();
        assert_eq!(json_text(&text), props.string);
        let number = props.number_json().unwrap();
        assert_eq!(json_number(&number), props.number);
    }

    #[test]
    fn a_date_survives_the_json() {
        let moment = chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap().naive_utc();
        let props = Props::of(&[property("when", PropertyValue::Date(moment))]);
        let text = props.date_json().unwrap();
        assert_eq!(json_date(&text), vec![("when".to_string(), moment)]);
    }
}
