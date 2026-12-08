//! Attribute validation with the first error Ajv (`allErrors: false`, with
//! `ajv-formats`) reports, for the keywords the SRS meta-schema allows in a
//! property. Keywords run in Ajv's order: `type`, then `const`, `enum`,
//! `not`, `anyOf`, `oneOf`, `allOf`, then the number, string, array and
//! object keywords.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use regex::Regex;
use serde_json::{Map, Value};

/// The first error: where it is and, for `required` and
/// `additionalProperties`, the property it names.
#[derive(Debug, Clone, PartialEq)]
pub struct Failure {
    pub path: Vec<String>,
    pub property: Option<String>,
}

impl Failure {
    /// `errorField`: the path joined with dots, then the property.
    pub fn field(&self, fallback: &str) -> String {
        let mut parts = self.path.clone();
        parts.extend(self.property.clone());
        let joined = parts
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(".");
        if joined.is_empty() {
            fallback.to_owned()
        } else {
            joined
        }
    }
}

fn fail(path: &[String]) -> Option<Failure> {
    Some(Failure {
        path: path.to_vec(),
        property: None,
    })
}

fn is_type(value: &Value, name: &str) -> bool {
    match name {
        "string" => value.is_string(),
        "number" => value.is_number(),
        "integer" => value
            .as_f64()
            .is_some_and(|n| n.fract() == 0.0 && n.is_finite()),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "null" => value.is_null(),
        _ => false,
    }
}

/// Deep equality as `fast-deep-equal` on parsed JSON.
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| equal(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| equal(v, w)))
        }
        _ => a == b,
    }
}

fn number(schema: &Map<String, Value>, key: &str) -> Option<f64> {
    schema.get(key).and_then(Value::as_f64)
}

fn pattern(source: &str) -> Option<Regex> {
    static CACHE: OnceLock<Mutex<HashMap<String, Option<Regex>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache.lock().unwrap();
    cache
        .entry(source.to_owned())
        .or_insert_with(|| Regex::new(source).ok())
        .clone()
}

fn days_in_month(year: u32, month: u32) -> u32 {
    match month {
        2 if (year.is_multiple_of(4) && !year.is_multiple_of(100)) || year.is_multiple_of(400) => {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

fn valid_date(text: &str) -> bool {
    let re = pattern(r"^(\d\d\d\d)-(\d\d)-(\d\d)$").unwrap();
    let Some(c) = re.captures(text) else {
        return false;
    };
    let (y, m, d): (u32, u32, u32) = (
        c[1].parse().unwrap(),
        c[2].parse().unwrap(),
        c[3].parse().unwrap(),
    );
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

fn valid_time(text: &str) -> bool {
    let re = pattern(r"(?i)^(\d\d):(\d\d):(\d\d(?:\.\d+)?)(z|([+-])(\d\d)(?::?(\d\d))?)$").unwrap();
    let Some(c) = re.captures(text) else {
        return false;
    };
    let hr: i32 = c[1].parse().unwrap();
    let min: i32 = c[2].parse().unwrap();
    let sec: f64 = c[3].parse().unwrap();
    let (tz_h, tz_m): (i32, i32) = (
        c.get(6).map_or(0, |x| x.as_str().parse().unwrap()),
        c.get(7).map_or(0, |x| x.as_str().parse().unwrap()),
    );
    if tz_h > 23 || tz_m > 59 {
        return false;
    }
    if hr <= 23 && min <= 59 && sec < 60.0 {
        return true;
    }
    // A leap second, at 23:59:60 UTC.
    let sign = if c.get(5).is_some_and(|x| x.as_str() == "-") {
        -1
    } else {
        1
    };
    let utc_min = min - tz_m * sign;
    let utc_hr = hr - tz_h * sign - i32::from(utc_min < 0);
    (utc_hr == 23 || utc_hr == -1) && (utc_min == 59 || utc_min == -1) && sec < 61.0
}

/// Whether text has a format, as `ajv-formats` in full mode. Unknown formats pass.
pub fn format_ok(format: &str, value: &Value) -> bool {
    if let Some(n) = value.as_f64() {
        return match format {
            "int32" => n.fract() == 0.0 && n.abs() <= 2_147_483_647.0,
            "int64" => n.fract() == 0.0,
            _ => true,
        };
    }
    let Some(text) = value.as_str() else {
        return true;
    };
    match format {
        "date" => valid_date(text),
        "time" => valid_time(text),
        "date-time" => {
            let Some(split) = text.find(['T', 't', ' ']) else { return false };
            valid_date(&text[..split]) && valid_time(&text[split + 1..])
        }
        "uuid" => pattern(r"(?i)^(?:urn:uuid:)?[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$").unwrap().is_match(text),
        "email" => pattern(r"(?i)^[a-z0-9!#$%&'*+/=?^_`{|}~-]+(?:\.[a-z0-9!#$%&'*+/=?^_`{|}~-]+)*@(?:[a-z0-9](?:[a-z0-9-]*[a-z0-9])?\.)+[a-z0-9](?:[a-z0-9-]*[a-z0-9])?$").unwrap().is_match(text),
        "hostname" => {
            text.trim_end_matches('.').len() <= 253
                && !text.is_empty()
                && pattern(r"(?i)^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[-0-9a-z]{0,61}[0-9a-z])?)*\.?$").unwrap().is_match(text)
        }
        "ipv4" => text.parse::<std::net::Ipv4Addr>().is_ok() && !text.split('.').any(|x| x.len() > 1 && x.starts_with('0')),
        "ipv6" => text.parse::<std::net::Ipv6Addr>().is_ok(),
        "uri" | "url" => {
            pattern(r"(?i)^[a-z][a-z0-9+\-.]*:").unwrap().is_match(text)
                && !text.chars().any(char::is_whitespace)
                && (format == "uri" || pattern(r"(?i)^(?:https?|ftp)://").unwrap().is_match(text))
        }
        "uri-reference" | "iri" | "iri-reference" | "uri-template" => !text.chars().any(char::is_whitespace),
        "byte" => pattern(r"^(?:[A-Za-z0-9+/]{4})*(?:[A-Za-z0-9+/]{2}==|[A-Za-z0-9+/]{3}=)?$").unwrap().is_match(text),
        "regex" => Regex::new(text).is_ok(),
        "json-pointer" => pattern(r"^(?:/(?:[^~/]|~0|~1)*)*$").unwrap().is_match(text),
        "relative-json-pointer" => pattern(r"^(?:0|[1-9][0-9]*)(?:#|(?:/(?:[^~/]|~0|~1)*)*)$").unwrap().is_match(text),
        "duration" => {
            pattern(r"^P(?:\d+W|(?:\d+Y)?(?:\d+M)?(?:\d+D)?(?:T(?:\d+H)?(?:\d+M)?(?:\d+(?:\.\d+)?S)?)?)$").unwrap().is_match(text)
                && text != "P"
                && !text.ends_with('T')
        }
        _ => true,
    }
}

fn code_points(text: &str) -> usize {
    text.chars().count()
}

/// Validate `data` against `schema`; the first error, if any.
pub fn first_error(schema: &Value, data: &Value, path: &mut Vec<String>) -> Option<Failure> {
    let schema = match schema {
        Value::Bool(true) => return None,
        Value::Bool(false) => return fail(path),
        Value::Object(map) => map,
        _ => return None,
    };

    match schema.get("type") {
        Some(Value::String(name)) if !is_type(data, name) => return fail(path),
        Some(Value::Array(names))
            if !names
                .iter()
                .any(|n| n.as_str().is_some_and(|n| is_type(data, n))) =>
        {
            return fail(path)
        }
        _ => {}
    }

    if let Some(constant) = schema.get("const") {
        if !equal(constant, data) {
            return fail(path);
        }
    }
    if let Some(Value::Array(options)) = schema.get("enum") {
        if !options.iter().any(|x| equal(x, data)) {
            return fail(path);
        }
    }
    if let Some(not) = schema.get("not") {
        if first_error(not, data, path).is_none() {
            return fail(path);
        }
    }
    if let Some(Value::Array(options)) = schema.get("anyOf") {
        if !options.iter().any(|x| first_error(x, data, path).is_none()) {
            return fail(path);
        }
    }
    if let Some(Value::Array(options)) = schema.get("oneOf") {
        if options
            .iter()
            .filter(|x| first_error(x, data, path).is_none())
            .count()
            != 1
        {
            return fail(path);
        }
    }
    if let Some(Value::Array(all)) = schema.get("allOf") {
        for part in all {
            if let Some(failure) = first_error(part, data, path) {
                return Some(failure);
            }
        }
    }

    if let Some(n) = data.as_f64() {
        if number(schema, "maximum").is_some_and(|m| n > m)
            || number(schema, "minimum").is_some_and(|m| n < m)
            || number(schema, "exclusiveMaximum").is_some_and(|m| n >= m)
            || number(schema, "exclusiveMinimum").is_some_and(|m| n <= m)
        {
            return fail(path);
        }
        if let Some(m) = number(schema, "multipleOf") {
            let ratio = n / m;
            if ratio.fract() != 0.0 || !ratio.is_finite() {
                return fail(path);
            }
        }
        if let Some(format) = schema.get("format").and_then(Value::as_str) {
            if !format_ok(format, data) {
                return fail(path);
            }
        }
    }

    if let Value::String(text) = data {
        let length = code_points(text);
        if number(schema, "maxLength").is_some_and(|m| length as f64 > m)
            || number(schema, "minLength").is_some_and(|m| (length as f64) < m)
        {
            return fail(path);
        }
        if let Some(source) = schema.get("pattern").and_then(Value::as_str) {
            if pattern(source).is_some_and(|re| !re.is_match(text)) {
                return fail(path);
            }
        }
        if let Some(format) = schema.get("format").and_then(Value::as_str) {
            if !format_ok(format, data) {
                return fail(path);
            }
        }
    }

    if let Value::Array(items) = data {
        if number(schema, "maxItems").is_some_and(|m| items.len() as f64 > m)
            || number(schema, "minItems").is_some_and(|m| (items.len() as f64) < m)
        {
            return fail(path);
        }
        if schema.get("uniqueItems") == Some(&Value::Bool(true)) {
            for (i, a) in items.iter().enumerate() {
                if items[..i].iter().any(|b| equal(a, b)) {
                    return fail(path);
                }
            }
        }
        if let Some(item_schema) = schema.get("items") {
            for (i, item) in items.iter().enumerate() {
                path.push(i.to_string());
                let failure = first_error(item_schema, item, path);
                path.pop();
                if failure.is_some() {
                    return failure;
                }
            }
        }
    }

    if let Value::Object(object) = data {
        if number(schema, "maxProperties").is_some_and(|m| object.len() as f64 > m)
            || number(schema, "minProperties").is_some_and(|m| (object.len() as f64) < m)
        {
            return fail(path);
        }
        if let Some(Value::Array(required)) = schema.get("required") {
            if let Some(missing) = required
                .iter()
                .filter_map(Value::as_str)
                .find(|name| !object.contains_key(*name))
            {
                return Some(Failure {
                    path: path.clone(),
                    property: Some(missing.to_owned()),
                });
            }
        }
        let properties = schema.get("properties").and_then(Value::as_object);
        match schema.get("additionalProperties") {
            Some(Value::Bool(false)) => {
                if let Some(extra) = object
                    .keys()
                    .find(|k| !properties.is_some_and(|p| p.contains_key(*k)))
                {
                    return Some(Failure {
                        path: path.clone(),
                        property: Some(extra.clone()),
                    });
                }
            }
            Some(additional @ Value::Object(_)) => {
                for (key, value) in object {
                    if properties.is_some_and(|p| p.contains_key(key)) {
                        continue;
                    }
                    path.push(key.clone());
                    let failure = first_error(additional, value, path);
                    path.pop();
                    if failure.is_some() {
                        return failure;
                    }
                }
            }
            _ => {}
        }
        if let Some(properties) = properties {
            for (key, property) in properties {
                if let Some(value) = object.get(key) {
                    path.push(key.clone());
                    let failure = first_error(property, value, path);
                    path.pop();
                    if failure.is_some() {
                        return failure;
                    }
                }
            }
        }
    }
    None
}

/// Validate a value; the first error, if any.
pub fn validate(schema: &Value, data: &Value) -> Option<Failure> {
    first_error(schema, data, &mut vec![])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reports_like_ajv() {
        let schema = json!({"type": "object", "additionalProperties": false, "properties": {
            "name": {"type": "string", "minLength": 2},
            "meta": {"type": "object", "required": ["x"], "properties": {"x": {"type": "integer"}}},
        }});
        assert_eq!(validate(&schema, &json!({"name": "ab"})), None);
        assert_eq!(
            validate(&schema, &json!({"name": "a"}))
                .unwrap()
                .field("body"),
            "name"
        );
        assert_eq!(
            validate(&schema, &json!({"meta": {}}))
                .unwrap()
                .field("body"),
            "meta.x"
        );
        assert_eq!(
            validate(&schema, &json!({"meta": {"x": 1.5}}))
                .unwrap()
                .field("body"),
            "meta.x"
        );
        assert_eq!(
            validate(&schema, &json!({"zzz": 1})).unwrap().field("body"),
            "zzz"
        );
        assert_eq!(validate(&schema, &json!([])).unwrap().field("body"), "body");
    }

    #[test]
    fn formats() {
        assert!(format_ok("date-time", &json!("2024-02-29T10:00:00Z")));
        assert!(!format_ok("date-time", &json!("2023-02-29T10:00:00Z")));
        assert!(!format_ok("date-time", &json!("2024-01-01T10:00:00")));
        assert!(format_ok("email", &json!("a@example.com")));
        assert!(!format_ok("email", &json!("nope")));
        assert!(format_ok(
            "uuid",
            &json!("01890a5d-ac96-774b-bcce-b302099a8057")
        ));
    }
}
