//! The SRS schema engine in Rust (design book, Implementation plan),
//! replacing `src/db/` piece by piece: loading schema files, deriving share
//! and join tables, building tables and views, and planning migrations. It
//! gives the same output as the TypeScript engine, checked by the schema
//! conformance suite and by `spec/native-schema.test.ts`.

pub mod access;
pub mod authored;
pub mod build;
pub mod columns;
pub mod conformance;
pub mod derive;
pub mod js;
pub mod load;
pub mod meta;
pub mod migration;
pub mod types;
pub mod views;

pub use build::build_schema;
pub use load::{load_schemas, LoadOptions};
pub use migration::{database_objects, plan_migration, state_of};
