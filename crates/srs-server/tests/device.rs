//! The embedded device store: create, read, change and delete as the owner,
//! reopen with the data kept, and migrate when the app's schemas change.

use serde_json::json;
use srs_server::device::{new_resource, Device};

const NOTE: &str = include_str!("../../../templates/owned-notes/note.yaml");

fn folder(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("srs-device-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

#[tokio::test]
async fn owner_can_create_read_change_and_delete() {
    let dir = folder("crud");
    let device = Device::open(&dir, &[("note.yaml", NOTE)]).await.unwrap();

    let created = device
        .request_json(
            "POST",
            "/note",
            Some(&new_resource(
                "note",
                json!({ "title": "First", "body": "hello" }),
            )),
        )
        .await;
    assert_eq!(
        created.status,
        201,
        "{}",
        String::from_utf8_lossy(&created.body)
    );
    let id = created.json()["data"]["id"].as_str().unwrap().to_owned();

    let list = device.request("GET", "/note?page[size]=20", None).await;
    assert_eq!(list.status, 200);
    assert_eq!(list.json()["data"].as_array().unwrap().len(), 1);

    let patch =
        json!({ "data": { "type": "note", "id": id, "attributes": { "title": "Renamed" } } });
    let changed = device
        .request_json("PATCH", &format!("/note/{id}"), Some(&patch))
        .await;
    assert_eq!(
        changed.status,
        200,
        "{}",
        String::from_utf8_lossy(&changed.body)
    );
    let one = device.request("GET", &format!("/note/{id}"), None).await;
    assert_eq!(one.json()["data"]["attributes"]["title"], "Renamed");

    let invalid = device
        .request_json(
            "POST",
            "/note",
            Some(&new_resource("note", json!({ "body": "no title" }))),
        )
        .await;
    assert_eq!(invalid.status, 400);

    let deleted = device.request("DELETE", &format!("/note/{id}"), None).await;
    assert_eq!(deleted.status, 204);
    let gone = device.request("GET", &format!("/note/{id}"), None).await;
    assert_eq!(gone.status, 404);

    device.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn reopening_keeps_the_data_and_the_owner() {
    let dir = folder("reopen");
    let device = Device::open(&dir, &[("note.yaml", NOTE)]).await.unwrap();
    let owner = device.owner().to_owned();
    let created = device
        .request_json(
            "POST",
            "/note",
            Some(&new_resource("note", json!({ "title": "Kept" }))),
        )
        .await;
    assert_eq!(created.status, 201);
    device.close().await;

    let device = Device::open(&dir, &[("note.yaml", NOTE)]).await.unwrap();
    assert_eq!(device.owner(), owner);
    let list = device.request("GET", "/note", None).await;
    assert_eq!(list.status, 200);
    assert_eq!(list.json()["data"][0]["attributes"]["title"], "Kept");
    device.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn opening_with_changed_schemas_migrates() {
    let dir = folder("migrate");
    let device = Device::open(&dir, &[("note.yaml", NOTE)]).await.unwrap();
    let created = device
        .request_json(
            "POST",
            "/note",
            Some(&new_resource("note", json!({ "title": "Before" }))),
        )
        .await;
    assert_eq!(created.status, 201);
    device.close().await;

    let with_pinned = NOTE.replace(
        "required:",
        "  pinned:\n    description: Pinned\n    type: boolean\nrequired:",
    );
    let tag = "$schema: https://json-schema.org/draft/2020-12/schema\ntitle: Tag\ntype: object\nadditionalProperties: false\nproperties:\n  name:\n    type: string\n    maxLength: 50\nrequired:\n  - name\n";
    let device = Device::open(&dir, &[("note.yaml", &with_pinned), ("tag.yaml", tag)])
        .await
        .unwrap();

    let list = device.request("GET", "/note", None).await;
    assert_eq!(list.json()["data"][0]["attributes"]["title"], "Before");
    let pinned = device
        .request_json(
            "POST",
            "/note",
            Some(&new_resource(
                "note",
                json!({ "title": "After", "pinned": true }),
            )),
        )
        .await;
    assert_eq!(
        pinned.status,
        201,
        "{}",
        String::from_utf8_lossy(&pinned.body)
    );
    assert_eq!(pinned.json()["data"]["attributes"]["pinned"], true);
    let tagged = device
        .request_json(
            "POST",
            "/tag",
            Some(&new_resource("tag", json!({ "name": "home" }))),
        )
        .await;
    assert_eq!(
        tagged.status,
        201,
        "{}",
        String::from_utf8_lossy(&tagged.body)
    );
    device.close().await;
    let _ = std::fs::remove_dir_all(&dir);
}
