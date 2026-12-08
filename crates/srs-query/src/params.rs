//! SQL with its parameters.

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde::{Deserialize, Deserializer};

/// One SQL parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Serialize for Param {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Param::Null => serializer.serialize_none(),
            Param::Integer(i) => serializer.serialize_i64(*i),
            Param::Real(f) => serializer.serialize_f64(*f),
            Param::Text(s) => serializer.serialize_str(s),
            Param::Bytes(bytes) => {
                let mut map = serializer.serialize_map(Some(1))?;
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                map.serialize_entry("hex", &hex)?;
                map.end()
            }
        }
    }
}

impl<'de> Deserialize<'de> for Param {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value {
            serde_json::Value::Null => Param::Null,
            serde_json::Value::Bool(b) => Param::Integer(b as i64),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Param::Integer(i),
                None => Param::Real(n.as_f64().unwrap_or(0.0)),
            },
            serde_json::Value::String(s) => Param::Text(s),
            serde_json::Value::Object(map) => {
                let hex = map.get("hex").and_then(|x| x.as_str()).unwrap_or_default();
                Param::Bytes(
                    (0..hex.len() / 2)
                        .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap_or(0))
                        .collect(),
                )
            }
            serde_json::Value::Array(_) => Param::Null,
        })
    }
}

/// A number as a parameter: whole numbers are integers, as JavaScript would bind them.
pub fn number(value: f64) -> Param {
    if value.fract() == 0.0 && value.abs() < 9.007_199_254_740_992e15 {
        Param::Integer(value as i64)
    } else {
        Param::Real(value)
    }
}

/// SQL and its parameters; empty SQL means no condition.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Scope {
    pub sql: String,
    pub params: Vec<Param>,
}

impl Scope {
    /// No condition.
    pub fn none() -> Self {
        Self::default()
    }

    /// Never true.
    pub fn never() -> Self {
        Self {
            sql: "0".into(),
            params: vec![],
        }
    }
}
