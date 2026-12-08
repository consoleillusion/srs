//! Row keys, as `src/server/ids.ts` and `uuid.ts`.

use std::sync::OnceLock;

use regex::Regex;
use srs_schema::types::{text, TableDef};

use crate::params::Param;

/// How a table's key is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdKind {
    Uuid,
    Integer,
    Text,
}

fn uuid_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$").unwrap()
    })
}

/// Whether text is a uuid.
pub fn is_uuid(value: &str) -> bool {
    uuid_pattern().is_match(value)
}

/// A uuid's 16 bytes.
pub fn uuid_to_bytes(value: &str) -> Option<Vec<u8>> {
    if !is_uuid(value) {
        return None;
    }
    let hex: String = value.chars().filter(|c| *c != '-').collect();
    Some(
        (0..16)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect(),
    )
}

/// `idKindOf`.
pub fn id_kind_of(table: &TableDef) -> IdKind {
    let column = table
        .columns
        .iter()
        .find(|x| x.column_name == table.id_column);
    match column {
        None => IdKind::Uuid,
        Some(c) if text(&c.schema, "format") == Some("uuid") => IdKind::Uuid,
        Some(c) if text(&c.schema, "type") == Some("integer") => IdKind::Integer,
        Some(_) => IdKind::Text,
    }
}

/// `isValidId`.
pub fn is_valid_id(table: &TableDef, value: &str) -> bool {
    match id_kind_of(table) {
        IdKind::Uuid => is_uuid(value),
        IdKind::Integer => {
            static PATTERN: OnceLock<Regex> = OnceLock::new();
            let pattern = PATTERN.get_or_init(|| Regex::new(r"^-?(0|[1-9][0-9]{0,18})$").unwrap());
            pattern.is_match(value)
                && value
                    .parse::<f64>()
                    .is_ok_and(|n| n.abs() <= 9_007_199_254_740_991.0)
        }
        IdKind::Text => !value.is_empty() && value.encode_utf16().count() <= 255,
    }
}

/// `idToDb`.
pub fn id_to_db(table: &TableDef, value: &str) -> Param {
    match id_kind_of(table) {
        IdKind::Uuid => uuid_to_bytes(value)
            .map(Param::Bytes)
            .unwrap_or(Param::Null),
        IdKind::Integer => crate::params::number(value.parse::<f64>().unwrap_or(f64::NAN)),
        IdKind::Text => Param::Text(value.to_owned()),
    }
}

/// `keyParam`: the key as a parameter, or null when it is not a valid key.
pub fn key_param(table: &TableDef, value: &str) -> Param {
    if is_valid_id(table, value) {
        id_to_db(table, value)
    } else {
        Param::Null
    }
}
