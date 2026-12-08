//! `checkSchema` in `src/db/meta-schema.ts`: a schema file checked against the
//! SRS meta-schema (`meta-schema.json`, the same rules the TypeScript engine
//! gives ajv). Problems are worded as the TypeScript engine words them; the
//! order of several problems in one file may differ.

use std::sync::OnceLock;

use serde_json::Value;

use crate::js::{number_string, stringify};

fn meta_schema() -> &'static Value {
    static META: OnceLock<Value> = OnceLock::new();
    META.get_or_init(|| {
        serde_json::from_str(include_str!("meta-schema.json")).expect("valid meta-schema")
    })
}

/// The SRS meta-schema, as JSON.
pub fn meta_schema_json() -> &'static Value {
    meta_schema()
}

struct Problem {
    keyword: &'static str,
    text: String,
}

fn pointer_segment(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn resolve<'a>(root: &'a Value, reference: &str) -> &'a Value {
    let mut at = root;
    for part in reference.trim_start_matches("#/").split('/') {
        at = &at[part.replace("~1", "/").replace("~0", "~")];
    }
    at
}

fn matches_type(value: &Value, name: &str) -> bool {
    match name {
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "object" => value.is_object(),
        "array" => value.is_array(),
        "null" => value.is_null(),
        "number" => value.is_number(),
        "integer" => value.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => false,
    }
}

fn check(schema: &Value, data: &Value, path: &str, out: &mut Vec<Problem>) {
    let root = meta_schema();
    let Some(rules) = schema.as_object() else {
        return;
    };
    let here = if path.is_empty() { "/" } else { path };
    let mut fail = |keyword: &'static str, message: String| {
        out.push(Problem {
            keyword,
            text: format!("{here}: {message}"),
        })
    };

    if let Some(Value::String(reference)) = rules.get("$ref") {
        return check(resolve(root, reference), data, path, out);
    }

    if let Some(kind) = rules.get("type") {
        let names: Vec<&str> = match kind {
            Value::String(s) => vec![s.as_str()],
            Value::Array(items) => items.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        if !names.iter().any(|name| matches_type(data, name)) {
            fail("type", format!("must be {}", names.join(",")));
            return;
        }
    }

    if let Some(n) = data.as_f64() {
        if let Some(min) = rules.get("minimum").and_then(Value::as_f64) {
            if n < min {
                fail(
                    "minimum",
                    format!(
                        "must be >= {}",
                        number_string(rules["minimum"].as_number().unwrap())
                    ),
                );
            }
        }
        if let Some(min) = rules.get("exclusiveMinimum").and_then(Value::as_f64) {
            if n <= min {
                fail(
                    "exclusiveMinimum",
                    format!(
                        "must be > {}",
                        number_string(rules["exclusiveMinimum"].as_number().unwrap())
                    ),
                );
            }
        }
    }

    if let Some(s) = data.as_str() {
        if let Some(min) = rules.get("minLength").and_then(Value::as_u64) {
            if (s.chars().count() as u64) < min {
                fail(
                    "minLength",
                    format!("must NOT have fewer than {min} characters"),
                );
            }
        }
    }

    if let Some(items) = data.as_array() {
        if let Some(min) = rules.get("minItems").and_then(Value::as_u64) {
            if (items.len() as u64) < min {
                fail("minItems", format!("must NOT have fewer than {min} items"));
            }
        }
        if rules.get("uniqueItems") == Some(&Value::Bool(true)) {
            'outer: for i in (0..items.len()).rev() {
                for j in (0..i).rev() {
                    if items[i] == items[j] {
                        fail("uniqueItems", format!("must NOT have duplicate items (items ## {j} and {i} are identical)"));
                        break 'outer;
                    }
                }
            }
        }
        if let Some(item_schema) = rules.get("items") {
            for (index, item) in items.iter().enumerate() {
                check(item_schema, item, &format!("{path}/{index}"), out);
            }
        }
    }

    if let Some(object) = data.as_object() {
        if let Some(Value::Array(required)) = rules.get("required") {
            for name in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(name) {
                    out.push(Problem {
                        keyword: "required",
                        text: format!("{here}: must have required property '{name}'"),
                    });
                }
            }
        }
        let properties = rules.get("properties").and_then(Value::as_object);
        match rules.get("additionalProperties") {
            Some(Value::Bool(false)) => {
                for key in object.keys() {
                    if properties.is_some_and(|p| p.contains_key(key)) {
                        continue;
                    }
                    let at = format!("{path}/{}", pointer_segment(key));
                    let text = if key.starts_with("x-") {
                        format!("{at}: unknown SRS keyword \"{key}\"")
                    } else {
                        format!("{at}: unsupported keyword \"{key}\"")
                    };
                    out.push(Problem {
                        keyword: "additionalProperties",
                        text,
                    });
                }
            }
            Some(extra @ Value::Object(_)) => {
                for (key, value) in object {
                    if !properties.is_some_and(|p| p.contains_key(key)) {
                        check(
                            extra,
                            value,
                            &format!("{path}/{}", pointer_segment(key)),
                            out,
                        );
                    }
                }
            }
            _ => {}
        }
        if let Some(properties) = properties {
            for (key, rule) in properties {
                if let Some(value) = object.get(key) {
                    check(
                        rule,
                        value,
                        &format!("{path}/{}", pointer_segment(key)),
                        out,
                    );
                }
            }
        }
    }

    if let Some(Value::Array(allowed)) = rules.get("enum") {
        if !allowed.contains(data) {
            let list: Vec<String> = allowed.iter().map(stringify).collect();
            out.push(Problem {
                keyword: "enum",
                text: format!("{here}: must be one of {}", list.join(", ")),
            });
        }
    }

    if let Some(Value::Array(branches)) = rules.get("anyOf") {
        let mut collected = Vec::new();
        let mut passed = false;
        for branch in branches {
            let mut errors = Vec::new();
            check(branch, data, path, &mut errors);
            if errors.is_empty() {
                passed = true;
                break;
            }
            collected.extend(errors);
        }
        if !passed {
            out.extend(collected);
        }
    }
}

/// The problems with a schema, or none.
pub fn check_schema(schema: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    check(meta_schema(), schema, "", &mut problems);
    let mut seen = std::collections::HashSet::new();
    problems
        .into_iter()
        .filter(|p| p.keyword != "anyOf")
        .map(|p| p.text)
        .filter(|text| seen.insert(text.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn accepts_a_plain_schema_and_names_unknown_keywords() {
        assert!(
            check_schema(&json!({"title": "Note", "properties": {"a": {"type": "string"}}}))
                .is_empty()
        );
        assert_eq!(
            check_schema(&json!({"title": "Note", "x-what": 1, "propertes": {}})),
            vec![
                "/x-what: unknown SRS keyword \"x-what\"",
                "/propertes: unsupported keyword \"propertes\""
            ]
        );
        assert_eq!(
            check_schema(&json!({"title": "Note", "x-access": {"read": "everyone"}})),
            vec!["/x-access/read: must be one of \"session\", \"public\""]
        );
        assert_eq!(
            check_schema(&json!({})),
            vec!["/: must have required property 'title'"]
        );
    }
}
