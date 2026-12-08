//! JavaScript behaviour the TypeScript engine relies on, reproduced exactly:
//! `localeCompare`, `JSON.stringify`, `String(value)`, `Date.parse`, and the
//! word splitting behind `snakeCase` and `pascalCase`.

use std::cmp::Ordering;
use std::sync::OnceLock;

use icu_collator::options::CollatorOptions;
use icu_collator::{Collator, CollatorBorrowed};
use regex::Regex;
use serde_json::{Map, Number, Value};

fn collator() -> &'static CollatorBorrowed<'static> {
    static COLLATOR: OnceLock<CollatorBorrowed<'static>> = OnceLock::new();
    COLLATOR.get_or_init(|| {
        Collator::try_new(Default::default(), CollatorOptions::default())
            .expect("root collation data")
    })
}

/// `a.localeCompare(b)` with the root locale, as Bun's ICU does it.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    collator().compare(a, b)
}

fn split_words(value: &str) -> Vec<String> {
    static LOWER_UPPER: OnceLock<Regex> = OnceLock::new();
    static UPPER_RUN: OnceLock<Regex> = OnceLock::new();
    static SEPARATOR: OnceLock<Regex> = OnceLock::new();
    let lower_upper = LOWER_UPPER.get_or_init(|| Regex::new(r"([a-z0-9])([A-Z])").unwrap());
    let upper_run = UPPER_RUN.get_or_init(|| Regex::new(r"([A-Z]+)([A-Z][a-z])").unwrap());
    let separator = SEPARATOR.get_or_init(|| Regex::new(r"[^a-zA-Z0-9]+").unwrap());
    let step = lower_upper.replace_all(value, "$1 $2");
    let step = upper_run.replace_all(&step, "$1 $2");
    separator
        .split(&step)
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `snakeCase` in `src/db/schema-types.ts`.
pub fn snake_case(value: &str) -> String {
    split_words(value)
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>()
        .join("_")
}

/// `pascalCase` in `src/db/schema-types.ts`.
pub fn pascal_case(value: &str) -> String {
    split_words(value)
        .iter()
        .map(|word| {
            let mut chars = word.chars();
            let first = chars
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default();
            first + chars.as_str()
        })
        .collect()
}

/// A number as JavaScript prints it.
pub fn number_string(number: &Number) -> String {
    if let Some(value) = number.as_i64() {
        return value.to_string();
    }
    if let Some(value) = number.as_u64() {
        return float_string(value as f64);
    }
    float_string(number.as_f64().unwrap_or(f64::NAN))
}

/// An `f64` as JavaScript prints it.
pub fn float_string(value: f64) -> String {
    let mut buffer = ryu_js::Buffer::new();
    buffer.format(value).to_owned()
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// `JSON.stringify(value)` without indentation.
pub fn stringify(value: &Value) -> String {
    let mut out = String::new();
    write_json(&mut out, value);
    out
}

fn write_json(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            let f = n.as_f64().unwrap_or(0.0);
            if f.is_finite() {
                out.push_str(&number_string(n))
            } else {
                out.push_str("null")
            }
        }
        Value::String(s) => write_string(out, s),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (i, (key, item)) in map.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_json(out, item);
            }
            out.push('}');
        }
    }
}

/// `String(value)`.
pub fn to_js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => number_string(n),
        Value::String(s) => s.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => to_js_string(other),
            })
            .collect::<Vec<_>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_owned(),
    }
}

/// Whether a value is truthy in JavaScript.
pub fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// `parseIsoTime` in `src/db/time.ts`: milliseconds since the epoch for an
/// ISO 8601 date (midnight UTC) or date and time (optional seconds, fraction
/// and `Z` or `±hh:mm`; without an offset, local time), every part in range.
pub fn date_parse(text: &str) -> Option<i64> {
    use chrono::{Duration, Local, LocalResult, NaiveDate, Offset, TimeZone};
    static ISO: OnceLock<Regex> = OnceLock::new();
    let iso = ISO.get_or_init(|| {
        Regex::new(r"^(\d{4})-(\d{2})-(\d{2})(?:T(\d{2}):(\d{2})(?::(\d{2})(?:\.(\d+))?)?(Z|[+-]\d{2}:\d{2})?)?$").unwrap()
    });
    let found = iso.captures(text)?;
    let number = |i: usize| {
        found
            .get(i)
            .map_or(0, |m| m.as_str().parse::<u32>().unwrap_or(u32::MAX))
    };
    let (year, month, day) = (number(1) as i32, number(2), number(3));
    let (hour, minute, second) = (number(4), number(5), number(6));
    let fraction = found
        .get(7)
        .map_or(String::new(), |m| m.as_str().to_owned());
    let millis: u32 = format!("{fraction:0<3}")[..3].parse().ok()?;
    if hour > 23 || minute > 59 || second > 59 {
        return None;
    }
    let naive = NaiveDate::from_ymd_opt(year, month, day)?
        .and_hms_milli_opt(hour, minute, second, millis)?;
    let has_time = found.get(4).is_some();
    match found.get(8).map(|m| m.as_str()) {
        _ if !has_time => Some(naive.and_utc().timestamp_millis()),
        Some("Z") => Some(naive.and_utc().timestamp_millis()),
        Some(offset) => {
            let sign = if offset.starts_with('-') { -1 } else { 1 };
            let (oh, om): (i64, i64) = (offset[1..3].parse().ok()?, offset[4..6].parse().ok()?);
            if oh > 23 || om > 59 {
                return None;
            }
            Some(naive.and_utc().timestamp_millis() - sign * (oh * 60 + om) * 60_000)
        }
        None => match Local.from_local_datetime(&naive) {
            LocalResult::Single(x) => Some(x.timestamp_millis()),
            LocalResult::Ambiguous(a, b) => Some(a.timestamp_millis().min(b.timestamp_millis())),
            LocalResult::None => {
                let before = Local
                    .from_local_datetime(&(naive - Duration::hours(3)))
                    .earliest()?;
                let offset = before.offset().fix().local_minus_utc() as i64;
                Some(naive.and_utc().timestamp_millis() - offset * 1000)
            }
        },
    }
}

/// Numbers as JavaScript holds them: a whole float becomes an integer, so
/// `1.0` from YAML or JSON compares and prints as `1`.
pub fn normalize_numbers(value: &mut Value) {
    match value {
        Value::Number(n) => {
            if n.as_i64().is_none() && n.as_u64().is_none() {
                if let Some(f) = n.as_f64() {
                    if f.fract() == 0.0 && f.abs() < 9.007_199_254_740_992e15 {
                        *n = Number::from(f as i64);
                    }
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(normalize_numbers),
        Value::Object(map) => map.values_mut().for_each(normalize_numbers),
        _ => {}
    }
}

/// The object inside a value, if it is one.
pub fn object(value: &Value) -> Option<&Map<String, Value>> {
    value.as_object()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_match_typescript() {
        assert_eq!(snake_case("Article Card"), "article_card");
        assert_eq!(snake_case("userGroup"), "user_group");
        assert_eq!(snake_case("HTTPServer"), "http_server");
        assert_eq!(snake_case("audit_log"), "audit_log");
        assert_eq!(pascal_case("user_group share"), "UserGroupShare");
        assert_eq!(pascal_case("HTTPServer"), "HTTPServer");
    }

    #[test]
    fn locale_compare_matches_bun() {
        // Each pair with the sign Bun's `localeCompare` gives.
        let cases = [
            ("a_b", "a1", Ordering::Less),
            ("a", "B", Ordering::Less),
            ("note", "note_share", Ordering::Less),
            ("article::tag", "article_card", Ordering::Greater),
            ("a b", "a_b", Ordering::Less),
            ("a-b", "a_b", Ordering::Greater),
            ("ab", "a_b", Ordering::Greater),
            ("A", "a", Ordering::Greater),
        ];
        for (a, b, expected) in cases {
            assert_eq!(locale_compare(a, b), expected, "{a} vs {b}");
        }
    }

    #[test]
    fn stringify_matches_javascript() {
        let mut value = json!({"a": [1.0, 1.5, "x\u{1}"], "b": null, "c": 1e21});
        normalize_numbers(&mut value);
        assert_eq!(
            stringify(&value),
            r#"{"a":[1,1.5,"x\u0001"],"b":null,"c":1e+21}"#
        );
        assert_eq!(to_js_string(&json!([1, null, "a"])), "1,,a");
    }
}
