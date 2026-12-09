//! `loadSchemas` in `src/db/load-schemas.ts`: schema files (JSON, or YAML
//! with one or more documents) from the system folder and the given folders
//! or files, with `$ref` resolved and each schema checked.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Number, Value};
use yaml_rust2::{Yaml, YamlLoader};

use crate::js::{locale_compare, normalize_numbers};
use crate::meta::check_schema;
use crate::types::{is_true, title, LoadedSchema, Result};

const SCHEMA_EXTENSIONS: [&str; 3] = [".json", ".yaml", ".yml"];

/// Where loading starts from.
pub struct LoadOptions {
    /// The folders or files to load, as absolute paths.
    pub targets: Vec<PathBuf>,
    /// The system schema folder.
    pub system_root: PathBuf,
    /// The package root; schemas inside it get import paths relative to it.
    pub package_root: PathBuf,
    /// The working folder; other schemas get import paths relative to it.
    pub cwd: PathBuf,
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|x| format!(".{}", x.to_string_lossy()))
        .unwrap_or_default()
}

fn display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn is_ignored(name: &str) -> bool {
    name.starts_with('.') || name.starts_with("README") || name.starts_with("LICENSE")
}

fn is_test_file(name: &str) -> bool {
    [".test.json", ".test.yaml", ".test.yml"]
        .iter()
        .any(|x| name.ends_with(x))
}

fn list_schema_files(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut candidates = Vec::new();
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", display(dir)))?;
    for entry in entries {
        let entry = entry.map_err(|e| e.to_string())?;
        if !entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if !is_ignored(&name) && !is_test_file(&name) {
            candidates.push(dir.join(name));
        }
    }
    let mut unsupported: Vec<String> = candidates
        .iter()
        .filter(|x| !SCHEMA_EXTENSIONS.contains(&extension(x).as_str()))
        .map(|x| display(x))
        .collect();
    if !unsupported.is_empty() {
        unsupported.sort();
        return Err(format!(
            "Unsupported schema files (expected {}):\n  {}",
            SCHEMA_EXTENSIONS.join(" or "),
            unsupported.join("\n  ")
        ));
    }
    candidates.sort_by_key(|x| display(x));
    Ok(candidates)
}

fn list_sources(target: &Path) -> Result<Vec<PathBuf>> {
    let info =
        fs::metadata(target).map_err(|_| format!("Schema path not found: {}", display(target)))?;
    if info.is_dir() {
        return list_schema_files(target);
    }
    if !SCHEMA_EXTENSIONS.contains(&extension(target).as_str()) {
        return Err(format!(
            "Unsupported schema file \"{}\" (expected {})",
            display(target),
            SCHEMA_EXTENSIONS.join(" or ")
        ));
    }
    Ok(vec![target.to_path_buf()])
}

/// A YAML value as JSON, keeping key order.
pub fn yaml_to_json(yaml: &Yaml) -> Value {
    match yaml {
        Yaml::Real(text) => {
            let parsed = match text.to_lowercase().as_str() {
                ".inf" | "+.inf" => f64::INFINITY,
                "-.inf" => f64::NEG_INFINITY,
                ".nan" => f64::NAN,
                _ => text.parse().unwrap_or(f64::NAN),
            };
            Number::from_f64(parsed)
                .map(Value::Number)
                .unwrap_or(Value::Null)
        }
        Yaml::Integer(i) => Value::Number((*i).into()),
        Yaml::String(s) => Value::String(s.clone()),
        Yaml::Boolean(b) => Value::Bool(*b),
        Yaml::Array(items) => Value::Array(items.iter().map(yaml_to_json).collect()),
        Yaml::Hash(hash) => {
            let mut map = Map::new();
            for (key, value) in hash {
                let key = match key {
                    Yaml::String(s) => s.clone(),
                    Yaml::Integer(i) => i.to_string(),
                    Yaml::Real(r) => r.clone(),
                    Yaml::Boolean(b) => b.to_string(),
                    Yaml::Null => "null".to_owned(),
                    other => format!("{other:?}"),
                };
                map.insert(key, yaml_to_json(value));
            }
            Value::Object(map)
        }
        Yaml::Alias(_) | Yaml::Null | Yaml::BadValue => Value::Null,
    }
}

fn parse_file(source: &Path) -> Result<Vec<Value>> {
    let text = fs::read_to_string(source).map_err(|e| format!("{}: {e}", display(source)))?;
    parse_text(source, &text)
}

/// The schema documents in a file's text: JSON for `.json`, YAML otherwise.
fn parse_text(source: &Path, text: &str) -> Result<Vec<Value>> {
    let mut values = if extension(source) == ".json" {
        let value: Value = serde_json::from_str(text)
            .map_err(|e| format!("{}: JSON parse failed: {e}", display(source)))?;
        vec![value]
    } else {
        let documents = YamlLoader::load_from_str(text).map_err(|e| {
            let marker = e.marker();
            let line_text = text
                .lines()
                .nth(marker.line().saturating_sub(1))
                .unwrap_or_default();
            format!(
                "{}: document 1: {} at line {}, column {}:\n\n{line_text}\n{}^\n",
                display(source),
                e.info(),
                marker.line(),
                marker.col() + 1,
                " ".repeat(marker.col())
            )
        })?;
        if documents.is_empty() {
            return Err(format!(
                "{}: YAML schema file holds no schema documents",
                display(source)
            ));
        }
        documents.iter().map(yaml_to_json).collect()
    };
    values.iter_mut().for_each(normalize_numbers);
    Ok(values)
}

/// `isSchemaObject` in `src/db/schema-types.ts`.
pub fn is_schema_object(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    let titled = object
        .get("title")
        .and_then(Value::as_str)
        .is_some_and(|t| !t.is_empty());
    let shaped = matches!(
        object.get("properties"),
        Some(Value::Object(_) | Value::Array(_) | Value::Null)
    ) || object.get("type") == Some(&Value::String("object".into()));
    titled && shaped
}

/// Lexically normalize a path (`.` and `..`), as Node's `path.resolve` does.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

fn pointer(root: &Value, fragment: &str) -> Option<Value> {
    if fragment.is_empty() || fragment == "/" {
        return Some(root.clone());
    }
    root.pointer(fragment).cloned()
}

struct Resolver {
    stack: Vec<String>,
}

impl Resolver {
    fn document(&self, file: &Path) -> Result<Value> {
        let shown = display(file);
        if !file.exists() {
            return Err(format!(
                "Error opening file {shown}: ENOENT: no such file or directory, open '{shown}'"
            ));
        }
        let mut values =
            parse_file(file).map_err(|e| format!("Error opening file {shown}: {e}"))?;
        if values.is_empty() {
            return Err(format!("Error opening file {shown}"));
        }
        Ok(values.remove(0))
    }

    /// Replace every `$ref` in `value`, resolving `#…` against `root` and
    /// other references against the folder of `file`.
    fn dereference(&mut self, value: &Value, root: &Value, file: &Path) -> Result<Value> {
        match value {
            Value::Array(items) => Ok(Value::Array(
                items
                    .iter()
                    .map(|x| self.dereference(x, root, file))
                    .collect::<Result<_>>()?,
            )),
            Value::Object(map) => {
                if let Some(Value::String(reference)) = map.get("$ref") {
                    let (path, fragment) = match reference.split_once('#') {
                        Some((path, fragment)) => (path, fragment),
                        None => (reference.as_str(), ""),
                    };
                    let (target_file, target_root) = if path.is_empty() {
                        (file.to_path_buf(), root.clone())
                    } else {
                        let target = normalize(&file.parent().unwrap_or(Path::new("/")).join(path));
                        let document = self.document(&target)?;
                        (target, document)
                    };
                    let id = format!("{}#{fragment}", display(&target_file));
                    if self.stack.contains(&id) {
                        return Err(format!(
                            "Circular $ref pointer found at {}#{fragment}",
                            display(file)
                        ));
                    }
                    let found = pointer(&target_root, fragment).ok_or_else(|| {
                        format!("Error resolving $ref pointer \"{reference}\". Token \"{fragment}\" does not exist.")
                    })?;
                    self.stack.push(id);
                    let resolved = self.dereference(&found, &target_root, &target_file);
                    self.stack.pop();
                    let mut resolved = resolved?;
                    if map.len() > 1 {
                        if let Value::Object(target) = &mut resolved {
                            for (key, item) in map {
                                if key != "$ref" {
                                    target.insert(key.clone(), self.dereference(item, root, file)?);
                                }
                            }
                        }
                    }
                    return Ok(resolved);
                }
                let mut out = Map::new();
                for (key, item) in map {
                    out.insert(key.clone(), self.dereference(item, root, file)?);
                }
                Ok(Value::Object(out))
            }
            other => Ok(other.clone()),
        }
    }
}

/// Node's `path.relative(from, to)`, with `/` separators.
fn relative(from: &Path, to: &Path) -> String {
    let (from, to) = (normalize(from), normalize(to));
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = from[common..].iter().map(|_| "..".to_owned()).collect();
    parts.extend(
        to[common..]
            .iter()
            .map(|x| x.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

fn load_from_file(source: &Path, options: &LoadOptions) -> Result<Vec<LoadedSchema>> {
    let inside = source.starts_with(&options.package_root);
    let base = if inside {
        &options.package_root
    } else {
        &options.cwd
    };
    let import_path = relative(base, source);
    let json = extension(source) == ".json";
    let mut loaded = Vec::new();
    for (index, value) in parse_file(source)?.into_iter().enumerate() {
        let schema = check_one(value, source, json, index)?;
        loaded.push(LoadedSchema {
            schema,
            source: display(source),
            import_path: import_path.clone(),
        });
    }
    Ok(loaded)
}

fn check_one(value: Value, source: &Path, json: bool, index: usize) -> Result<Map<String, Value>> {
    let place = if json {
        display(source)
    } else {
        format!("{}: document {}", display(source), index + 1)
    };
    if !is_schema_object(&value) {
        return Err(if json {
            format!("{place}: JSON schema file must hold one schema object with a title")
        } else {
            format!("{place} is not a schema object: it needs a title and either properties or type \"object\"")
        });
    }
    let schema = Resolver { stack: vec![] }
        .dereference(&value, &value, source)
        .map_err(|e| format!("{place}: {e}"))?;
    let problems = check_schema(&schema);
    if !problems.is_empty() {
        return Err(format!(
            "{place}: invalid schema\n  {}",
            problems.join("\n  ")
        ));
    }
    match schema {
        Value::Object(map) => Ok(map),
        _ => unreachable!("checked as an object"),
    }
}

/// Sort loaded schemas: system first, then by title, then by import path.
pub fn sort_loaded(loaded: &mut [LoadedSchema]) {
    loaded.sort_by(|a, b| {
        is_true(&b.schema, "x-system")
            .cmp(&is_true(&a.schema, "x-system"))
            .then_with(|| locale_compare(&title(&a.schema), &title(&b.schema)))
            .then_with(|| locale_compare(&a.import_path, &b.import_path))
    });
}

/// Load every schema from the system folder and the targets.
pub fn load_schemas(options: &LoadOptions) -> Result<Vec<LoadedSchema>> {
    let mut files = Vec::new();
    for target in std::iter::once(&options.system_root).chain(&options.targets) {
        files.extend(list_sources(target)?);
    }
    let mut seen = HashSet::new();
    let mut loaded = Vec::new();
    for file in files {
        if seen.insert(file.clone()) {
            loaded.extend(load_from_file(&file, options)?);
        }
    }
    sort_loaded(&mut loaded);
    Ok(loaded)
}

/// Check and load schemas given as values, as if each were a JSON file at
/// `source`; for the conformance cases.
pub fn load_values(values: Vec<(String, String, Value)>) -> Result<Vec<LoadedSchema>> {
    values
        .into_iter()
        .map(|(source, import_path, mut value)| {
            normalize_numbers(&mut value);
            let schema = check_one(value, Path::new(&source), true, 0)?;
            Ok(LoadedSchema {
                schema,
                source,
                import_path,
            })
        })
        .collect()
}

/// Load the system schemas from text built into a program, and every schema
/// in `targets` with import paths relative to `cwd`; as [`load_schemas`]
/// with the system folder at `src/schema/system/` of the package.
pub fn load_schemas_embedded(
    system: &[(&str, &str)],
    targets: &[PathBuf],
    cwd: &Path,
) -> Result<Vec<LoadedSchema>> {
    let mut loaded = Vec::new();
    for (import_path, text) in system {
        let documents = YamlLoader::load_from_str(text)
            .map_err(|e| format!("{import_path}: document 1: {e}"))?;
        for (index, document) in documents.iter().enumerate() {
            let mut value = yaml_to_json(document);
            normalize_numbers(&mut value);
            let schema = check_one(value, Path::new(import_path), false, index)?;
            loaded.push(LoadedSchema {
                schema,
                source: (*import_path).to_owned(),
                import_path: (*import_path).to_owned(),
            });
        }
    }
    let options = LoadOptions {
        targets: targets.to_vec(),
        system_root: PathBuf::new(),
        package_root: PathBuf::from("/\0no-package"),
        cwd: cwd.to_path_buf(),
    };
    let mut seen = HashSet::new();
    for target in targets {
        for file in list_sources(target)? {
            if seen.insert(file.clone()) {
                loaded.extend(load_from_file(&file, &options)?);
            }
        }
    }
    sort_loaded(&mut loaded);
    Ok(loaded)
}

/// Load the system schemas and an app's schema files from their text, as
/// [`load_schemas`] loads folders: `files` holds each file's name, which is
/// its import path, and text. A `$ref` to another file is not followed.
pub fn load_schemas_from_texts(
    system: &[(&str, &str)],
    files: &[(&str, &str)],
) -> Result<Vec<LoadedSchema>> {
    let mut loaded = Vec::new();
    for (name, text) in system.iter().chain(files) {
        let source = Path::new(name);
        let json = extension(source) == ".json";
        for (index, value) in parse_text(source, text)?.into_iter().enumerate() {
            let schema = check_one(value, source, json, index)?;
            loaded.push(LoadedSchema {
                schema,
                source: (*name).to_owned(),
                import_path: (*name).to_owned(),
            });
        }
    }
    sort_loaded(&mut loaded);
    Ok(loaded)
}
