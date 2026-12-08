//! Access decisions as SQL conditions, as `src/server/scope.ts` and the
//! row helpers in `rows.ts`.

use serde::Deserialize;
use serde_json::Value;
use srs_schema::types::{text, TableDef};
use srs_schema::views::quote;

use crate::ids::uuid_to_bytes;
use crate::params::{Param, Scope};
use crate::registry::{Registry, ResourceMeta};

const MAX_INHERIT_DEPTH: usize = 3;

/// Who is asking.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewer {
    #[serde(default)]
    pub user_id: Option<String>,
    #[serde(default)]
    pub anonymous: bool,
    #[serde(default)]
    pub roles: Vec<String>,
    #[serde(default)]
    pub signed: bool,
}

/// `fromSql`.
pub fn from_sql(resource: &ResourceMeta, alias: &str) -> String {
    format!(
        "{} AS {}",
        quote(if resource.read_only {
            &resource.view
        } else {
            &resource.table
        }),
        quote(alias)
    )
}

/// `keySql`.
pub fn key_sql(resource: &ResourceMeta, alias: &str) -> String {
    format!(
        "{}.{}",
        quote(alias),
        quote(if resource.read_only {
            "_key"
        } else {
            &resource.definition.id_column
        })
    )
}

fn user_param(resource: &ResourceMeta, user: &str) -> Param {
    if resource.read_only {
        Param::Text(user.to_owned())
    } else {
        Param::Bytes(uuid_to_bytes(user).unwrap_or_default())
    }
}

/// `ownedBy`.
pub fn owned_by(resource: &ResourceMeta, alias: &str, user: &str) -> Scope {
    Scope {
        sql: format!("{}.`owner` = ?", quote(alias)),
        params: vec![user_param(resource, user)],
    }
}

/// `granted`: whether one of the viewer's roles allows the operation on every row.
pub fn granted(viewer: &Viewer, resource: &ResourceMeta, operation: &str) -> bool {
    resource
        .definition
        .access
        .roles
        .iter()
        .any(|(role, operations)| {
            operations.iter().any(|x| x == operation) && viewer.roles.contains(role)
        })
}

fn shared_with(definition: &TableDef, row_id: &str, user: &str, grant: &str) -> Scope {
    let bytes = Param::Bytes(uuid_to_bytes(user).unwrap_or_default());
    let table = &definition.table_name;
    Scope {
        sql: format!(
            "EXISTS (SELECT 1 FROM {} AS `s` WHERE `s`.{} = {row_id} AND `s`.{} AND (`s`.`user_id` = ? OR `s`.`user_group_id` IN (SELECT `m`.`user_group_id` FROM `user_group_membership` AS `m` WHERE `m`.`user_id` = ?)))",
            quote(&format!("{table}_share")),
            quote(&format!("{table}_id")),
            quote(grant)
        ),
        params: vec![bytes.clone(), bytes],
    }
}

fn any_of(scopes: Vec<Scope>) -> Scope {
    if scopes.iter().any(|x| x.sql.is_empty()) {
        return Scope::none();
    }
    Scope {
        sql: format!(
            "({})",
            scopes
                .iter()
                .map(|x| x.sql.as_str())
                .collect::<Vec<_>>()
                .join(" OR ")
        ),
        params: scopes.into_iter().flat_map(|x| x.params).collect(),
    }
}

/// `readScope`: the rows of a resource the viewer may read.
pub fn read_scope(
    viewer: &Viewer,
    resource: &ResourceMeta,
    registry: &Registry,
    alias: &str,
    depth: usize,
) -> Scope {
    let access = &resource.definition.access;
    if viewer.user_id.is_none() && !viewer.anonymous {
        return Scope::none();
    }
    if access.signed.iter().any(|x| x == "read") && !viewer.signed {
        return Scope::never();
    }
    if granted(viewer, resource, "read") {
        return Scope::none();
    }
    let a = quote(alias);
    let mut scopes = Vec::new();
    if let Some(user) = &viewer.user_id {
        let owned = owned_by(resource, alias, user);
        scopes.push(Scope {
            sql: format!(
                "{} OR {a}.`visibility` IN ('public', 'authenticated')",
                owned.sql
            ),
            params: owned.params,
        });
        if access.shareable {
            let shared = shared_with(
                &resource.definition,
                &key_sql(resource, alias),
                user,
                "can_read",
            );
            scopes.push(Scope {
                sql: format!("({a}.`visibility` = 'shared' AND {})", shared.sql),
                params: shared.params,
            });
        }
    } else if access.read == "public" {
        scopes.push(Scope {
            sql: format!("{a}.`visibility` = 'public'"),
            params: vec![],
        });
    }

    let relation = access
        .inherit
        .as_ref()
        .and_then(|label| resource.definition.relations.get(label))
        .and_then(Value::as_object);
    let parent = relation
        .and_then(|r| text(r, "table"))
        .and_then(|t| registry.get(t));
    if let (Some(relation), Some(parent)) = (relation, parent) {
        if let Some(foreign_key) = text(relation, "foreignKey").filter(|x| !x.is_empty()) {
            if depth < MAX_INHERIT_DEPTH {
                let p = format!("p{depth}");
                let inner = read_scope(viewer, parent, registry, &p, depth + 1);
                scopes.push(Scope {
                    sql: format!(
                        "EXISTS (SELECT 1 FROM {} WHERE {} = {a}.{}{})",
                        from_sql(parent, &p),
                        key_sql(parent, &p),
                        quote(foreign_key),
                        if inner.sql.is_empty() {
                            String::new()
                        } else {
                            format!(" AND {}", inner.sql)
                        }
                    ),
                    params: inner.params,
                });
            }
        }
    }
    if scopes.is_empty() {
        Scope::never()
    } else {
        any_of(scopes)
    }
}

/// `writeScope`: the rows the viewer may update.
pub fn write_scope(viewer: &Viewer, resource: &ResourceMeta) -> Scope {
    let Some(user) = &viewer.user_id else {
        return if viewer.anonymous {
            Scope::never()
        } else {
            Scope::none()
        };
    };
    if granted(viewer, resource, "update") {
        return Scope::none();
    }
    let mut scopes = vec![owned_by(resource, &resource.view, user)];
    if resource.definition.access.shareable {
        scopes.push(shared_with(
            &resource.definition,
            &key_sql(resource, &resource.view),
            user,
            "can_write",
        ));
    }
    any_of(scopes)
}

/// `deleteScope`: the rows the viewer may delete.
pub fn delete_scope(viewer: &Viewer, resource: &ResourceMeta) -> Scope {
    let Some(user) = &viewer.user_id else {
        return if viewer.anonymous {
            Scope::never()
        } else {
            Scope::none()
        };
    };
    if granted(viewer, resource, "delete") {
        return Scope::none();
    }
    owned_by(resource, &resource.view, user)
}

/// `quickRead`: whether a row already read is readable, or `None` when only the database can tell.
pub fn quick_read(
    viewer: &Viewer,
    resource: &ResourceMeta,
    row: &serde_json::Map<String, Value>,
) -> Option<bool> {
    let access = &resource.definition.access;
    if viewer.user_id.is_none() && !viewer.anonymous {
        return Some(true);
    }
    if access.signed.iter().any(|x| x == "read") && !viewer.signed {
        return Some(false);
    }
    let visibility = row.get("visibility").and_then(Value::as_str);
    if let Some(user) = &viewer.user_id {
        if row.get("owner").and_then(Value::as_str) == Some(user.as_str())
            || matches!(visibility, Some("public" | "authenticated"))
        {
            return Some(true);
        }
    }
    if viewer.anonymous && access.read == "public" && visibility == Some("public") {
        return Some(true);
    }
    if access.shareable
        || access.inherit.as_ref().is_some_and(|x| !x.is_empty())
        || !access.roles.is_empty()
    {
        None
    } else {
        Some(false)
    }
}
