//! The SRS query compiler and access decisions in Rust (design book,
//! Implementation plan), replacing `src/server/query.ts`, `read.ts`,
//! `scope.ts`, `registry.ts`, `rows.ts` and `ids.ts`. It turns JSON:API list
//! queries and access rules into SQL and parameters; running the SQL stays
//! with the caller until storage moves to Rust.

pub mod conformance;
pub mod ids;
pub mod params;
pub mod query;
pub mod read;
pub mod registry;
pub mod scope;
