//! JSON as block YAML, in the style the `yaml` package prints with
//! `lineWidth: 0`: plain scalars where they read back as the same string,
//! double quotes otherwise, and sequences indented under their key.

use serde_json::Value;

fn looks_like_other_type(text: &str) -> bool {
    let lower = text.to_lowercase();
    if matches!(
        text,
        "~" | "null" | "Null" | "NULL" | "true" | "True" | "TRUE" | "false" | "False" | "FALSE"
    ) {
        return true;
    }
    if matches!(lower.as_str(), ".inf" | "-.inf" | "+.inf" | ".nan") {
        return true;
    }
    let digits = |s: &str, radix: u32| !s.is_empty() && s.chars().all(|c| c.is_digit(radix));
    let unsigned = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits(unsigned, 10)
        || text.strip_prefix("0o").is_some_and(|s| digits(s, 8))
        || text.strip_prefix("0x").is_some_and(|s| digits(s, 16))
    {
        return true;
    }
    // A float: digits with an optional point and exponent.
    let (mantissa, exponent) = match unsigned.find(['e', 'E']) {
        Some(at) => (&unsigned[..at], Some(&unsigned[at + 1..])),
        None => (unsigned, None),
    };
    let mantissa_ok = match mantissa.split_once('.') {
        Some((a, b)) => {
            (a.is_empty() || digits(a, 10))
                && (b.is_empty() || digits(b, 10))
                && !(a.is_empty() && b.is_empty())
        }
        None => digits(mantissa, 10),
    };
    let exponent_ok = exponent.is_none_or(|e| digits(e.strip_prefix(['-', '+']).unwrap_or(e), 10));
    mantissa_ok && exponent_ok
}

fn plain_ok(text: &str) -> bool {
    if text.is_empty()
        || text.trim() != text
        || text.contains('\n')
        || text.chars().any(|c| c.is_control())
    {
        return false;
    }
    let mut chars = text.chars();
    let first = chars.next().unwrap();
    let second = chars.next();
    if matches!(first, '-' | '?' | ':') && second.is_none_or(|c| c == ' ') {
        return false;
    }
    if ",[]{}#&*!|>'\"%@`".contains(first) {
        return false;
    }
    if text.contains(": ") || text.contains(" #") || text.ends_with(':') {
        return false;
    }
    !looks_like_other_type(text)
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\x{:02X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn string(text: &str) -> String {
    if plain_ok(text) {
        text.to_owned()
    } else {
        quoted(text)
    }
}

fn scalar(value: &Value) -> String {
    match value {
        Value::Null => "null".into(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => srs_schema::js::number_string(n),
        Value::String(s) => string(s),
        Value::Array(_) => "[]".into(),
        Value::Object(_) => "{}".into(),
    }
}

fn is_block(value: &Value) -> bool {
    matches!(value, Value::Array(a) if !a.is_empty())
        || matches!(value, Value::Object(o) if !o.is_empty())
}

/// The lines of a block node, unindented.
fn lines(value: &Value) -> Vec<String> {
    match value {
        Value::Object(map) if !map.is_empty() => {
            let mut out = Vec::new();
            for (key, item) in map {
                if is_block(item) {
                    out.push(format!("{}:", string(key)));
                    let indent =
                        if matches!(item, Value::Object(_)) || matches!(item, Value::Array(_)) {
                            "  "
                        } else {
                            ""
                        };
                    out.extend(
                        lines(item)
                            .into_iter()
                            .map(|line| format!("{indent}{line}")),
                    );
                } else {
                    out.push(format!("{}: {}", string(key), scalar(item)));
                }
            }
            out
        }
        Value::Array(items) if !items.is_empty() => {
            let mut out = Vec::new();
            for item in items {
                if is_block(item) {
                    let mut inner = lines(item).into_iter();
                    out.push(format!("- {}", inner.next().unwrap_or_default()));
                    out.extend(inner.map(|line| format!("  {line}")));
                } else {
                    out.push(format!("- {}", scalar(item)));
                }
            }
            out
        }
        other => vec![scalar(other)],
    }
}

/// A document: the value's lines and a final newline.
pub fn stringify(value: &Value) -> String {
    lines(value).join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn prints_like_the_yaml_package() {
        let value = json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "title": "Order Items",
            "description": "Imported from the table \"orders\". Rows are private.",
            "required": ["order_id", "sku"],
            "x-unique-constraints": [["order_id", "sku"]],
            "properties": { "qty": { "type": "integer", "default": 1 }, "price": { "default": 19.5 } },
            "odd": ["true", "12", "", "a: b", "- x", "-x", "#c"],
        });
        assert_eq!(
            stringify(&value),
            "$schema: https://json-schema.org/draft/2020-12/schema\ntitle: Order Items\ndescription: Imported from the table \"orders\". Rows are private.\nrequired:\n  - order_id\n  - sku\nx-unique-constraints:\n  - - order_id\n    - sku\nproperties:\n  qty:\n    type: integer\n    default: 1\n  price:\n    default: 19.5\nodd:\n  - \"true\"\n  - \"12\"\n  - \"\"\n  - \"a: b\"\n  - \"- x\"\n  - -x\n  - \"#c\"\n"
        );
    }
}
