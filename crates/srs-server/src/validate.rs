//! Checking the account routes' bodies against their small JSON schemas, with
//! the error Ajv reports first: a missing required property, then an
//! unknown property, then the first property that fails.

use serde_json::{Map, Value};

use crate::error::{bad_request_at, ApiError};

/// What one property must be.
#[derive(Clone, Copy)]
pub enum Field {
    /// A string with a length range, in code points.
    Text {
        min: usize,
        max: Option<usize>,
    },
    /// A non-empty string of base64url characters.
    Base64Url,
    /// A canonical UUID.
    Uuid,
    Boolean,
}

/// An object schema with `additionalProperties: false`.
pub struct Spec {
    pub required: &'static [&'static str],
    pub properties: &'static [(&'static str, Field)],
}

fn fits(field: Field, value: &Value) -> bool {
    match (field, value) {
        (Field::Text { min, max }, Value::String(s)) => {
            let length = s.chars().count();
            length >= min && max.is_none_or(|max| length <= max)
        }
        (Field::Base64Url, Value::String(s)) => {
            !s.is_empty()
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        }
        (Field::Uuid, Value::String(s)) => crate::util::is_uuid(s),
        (Field::Boolean, Value::Bool(_)) => true,
        _ => false,
    }
}

fn invalid(field: &str) -> ApiError {
    bad_request_at(format!("\"{field}\" is invalid"), field)
}

/// Check a body, giving back its object.
pub fn check(spec: &Spec, value: Value) -> Result<Map<String, Value>, ApiError> {
    let Value::Object(object) = value else {
        return Err(invalid("body"));
    };
    if let Some(missing) = spec
        .required
        .iter()
        .find(|name| !object.contains_key(**name))
    {
        return Err(invalid(missing));
    }
    if let Some(extra) = object
        .keys()
        .find(|key| !spec.properties.iter().any(|(name, _)| name == key))
    {
        return Err(invalid(extra));
    }
    for (name, field) in spec.properties {
        if let Some(value) = object.get(*name) {
            if !fits(*field, value) {
                return Err(invalid(name));
            }
        }
    }
    Ok(object)
}

/// A string property known to be there after [`check`].
pub fn string(object: &Map<String, Value>, name: &str) -> String {
    object
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

/// `bytes(value, field)`: base64url, or a 400 naming the field.
pub fn bytes(value: &str, field: &str) -> Result<Vec<u8>, ApiError> {
    crate::util::from_b64(value)
        .ok_or_else(|| bad_request_at(format!("\"{field}\" is not base64url"), field))
}

/// `uuidOrBadRequest`.
pub fn uuid_param(value: &str) -> Result<Vec<u8>, ApiError> {
    crate::util::uuid_bytes(value)
        .ok_or_else(|| bad_request_at("\"id\" must be a canonical UUID", "id"))
}
