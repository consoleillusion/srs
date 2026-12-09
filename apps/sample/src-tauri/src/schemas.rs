//! The schema files the app carries, built into the program: the device store
//! is created and migrated from these on every start.

/// Each schema file's name and text.
pub const FILES: &[(&str, &str)] = &[
    ("note.yaml", include_str!("../../schemas/note.yaml")),
    ("task.yaml", include_str!("../../schemas/task.yaml")),
];

/// The app's own resource types, in the order the screens list them.
pub const TYPES: &[&str] = &["note", "task"];
