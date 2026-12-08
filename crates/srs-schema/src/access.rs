//! `normalizeAccess` in `src/db/access.ts`: `x-access` with its defaults.

use indexmap::IndexMap;
use serde_json::Value;

use crate::js::to_js_string;
use crate::types::{text, title, AccessConfig, Object, Result};

/// Visibilities in their fixed order.
pub const VISIBILITIES: [&str; 4] = ["private", "shared", "authenticated", "public"];
const OPERATIONS: [&str; 4] = ["read", "create", "update", "delete"];
const KEYS: [&str; 9] = [
    "read",
    "create",
    "visibility",
    "defaultVisibility",
    "shareable",
    "signed",
    "roles",
    "inherit",
    "audited",
];

/// A schema's access rules with defaults filled in.
pub fn normalize_access(schema: &Object) -> Result<AccessConfig> {
    let name = title(schema);
    let fail = |message: String| -> String { format!("{name}: x-access {message}") };
    let empty = Object::new();
    let raw = match schema.get("x-access") {
        None | Some(Value::Null) => &empty,
        Some(Value::Object(map)) => map,
        Some(_) => return Err(fail("must be an object".into())),
    };
    for key in raw.keys() {
        if !KEYS.contains(&key.as_str()) {
            return Err(fail(format!("has unknown key \"{key}\"")));
        }
    }
    let present = |key: &str| raw.get(key).filter(|x| !x.is_null());

    let level = |key: &str, allowed: &[&str]| -> Result<String> {
        let value = present(key)
            .cloned()
            .unwrap_or(Value::String("session".into()));
        match value.as_str() {
            Some(found) if allowed.contains(&found) => Ok(found.to_owned()),
            _ => Err(fail(format!("{key} must be one of {}", allowed.join(", ")))),
        }
    };
    let operations = |key: &str, value: Option<&Value>| -> Result<Vec<String>> {
        let bad = || {
            fail(format!(
                "{key} must be a boolean or a list of {}",
                OPERATIONS.join(", ")
            ))
        };
        match value {
            Some(Value::Bool(true)) => Ok(OPERATIONS.iter().map(|x| x.to_string()).collect()),
            None | Some(Value::Bool(false)) => Ok(vec![]),
            Some(Value::Array(items)) => items
                .iter()
                .map(|x| match x.as_str() {
                    Some(op) if OPERATIONS.contains(&op) => Ok(op.to_owned()),
                    _ => Err(bad()),
                })
                .collect(),
            Some(_) => Err(bad()),
        }
    };

    let shareable = match present("shareable") {
        None => false,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(fail("shareable must be a boolean".into())),
    };

    let visibility: Vec<Value> = match present("visibility") {
        Some(Value::Array(items)) => items.clone(),
        Some(_) => vec![],
        None => VISIBILITIES
            .iter()
            .filter(|x| **x != "shared" || shareable)
            .map(|x| Value::String(x.to_string()))
            .collect(),
    };
    let valid_list = matches!(present("visibility"), None | Some(Value::Array(_)));
    if !valid_list
        || visibility.is_empty()
        || visibility
            .iter()
            .any(|x| !x.as_str().is_some_and(|v| VISIBILITIES.contains(&v)))
    {
        return Err(fail(format!(
            "visibility must list values from {}",
            VISIBILITIES.join(", ")
        )));
    }
    let visibility: Vec<String> = visibility
        .iter()
        .map(|x| x.as_str().unwrap().to_owned())
        .collect();
    if visibility.iter().any(|x| x == "shared") && !shareable {
        return Err(fail("visibility \"shared\" needs shareable: true".into()));
    }

    let default_visibility = present("defaultVisibility")
        .cloned()
        .unwrap_or(Value::String("private".into()));
    let default_visibility = match default_visibility.as_str() {
        Some(v) if visibility.iter().any(|x| x == v) => v.to_owned(),
        _ => {
            return Err(fail(format!(
                "defaultVisibility \"{}\" is not an allowed visibility",
                to_js_string(&default_visibility)
            )))
        }
    };

    let mut roles = IndexMap::new();
    match present("roles") {
        None => {}
        Some(Value::Object(map)) => {
            for (role, value) in map {
                roles.insert(
                    role.clone(),
                    operations(&format!("roles.{role}"), Some(value))?,
                );
            }
        }
        Some(_) => {
            return Err(fail(
                "roles must be an object of role name to operations".into(),
            ))
        }
    }

    if let Some(inherit) = raw.get("inherit") {
        if !inherit.as_str().is_some_and(|x| !x.is_empty()) {
            return Err(fail("inherit must name a to-one relation".into()));
        }
    }

    Ok(AccessConfig {
        read: level("read", &["session", "public"])?,
        create: level("create", &["session", "public", "role", "none"])?,
        visibility,
        default_visibility,
        shareable,
        signed: operations("signed", raw.get("signed"))?,
        roles,
        inherit: text(raw, "inherit")
            .filter(|x| !x.is_empty())
            .map(str::to_owned),
        audited: operations("audited", raw.get("audited"))?,
    })
}
