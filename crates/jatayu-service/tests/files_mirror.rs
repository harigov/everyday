//! The mirror's two server commands, end to end against a real vault:
//! `list_file_index` (what a desktop keeps a copy of) and
//! `replace_file_content` (a compare-and-swap of one file's bytes).
//!
//! A personal vault, on purpose: the host mode is fixed once per process, so
//! the multi-user half (a sealed file's `folder/name` path, `includeSealed`)
//! is tested in the core's own unit tests, not here.

use jatayu_core::files::{FileOrigin, ImportOptions};
use jatayu_service::Service;
use jatayu_service::ctx::{Ctx, Scope};
use jatayu_service::error::{CommandError, codes};
use serde_json::{Value, json};
use std::sync::Arc;

#[allow(dead_code)]
mod support;

async fn call(svc: &Arc<Service>, name: &str, args: Value) -> Value {
    svc.call(Ctx::local(), name, args).await.unwrap_or_else(|e| panic!("{name}: {e}"))
}

async fn fails(svc: &Arc<Service>, ctx: Ctx, name: &str, args: Value) -> CommandError {
    svc.call(ctx, name, args).await.expect_err("expected a failure")
}

fn plain(origin: FileOrigin) -> ImportOptions {
    ImportOptions { encrypted: Some(false), ..ImportOptions::new(origin) }
}

/// Stage `bytes` as an upload of a plain file and answer its token.
async fn staged(svc: &Arc<Service>, bytes: &[u8]) -> String {
    let ticket = call(
        svc,
        "begin_upload",
        json!({ "name": "x.txt", "size": bytes.len(), "encrypted": false }),
    )
    .await;
    let upload = ticket["upload"].as_str().unwrap().to_string();
    let vault = svc.require().unwrap();
    vault.upload_chunk(&upload, 0, bytes).unwrap();
    upload
}

async fn index(svc: &Arc<Service>, args: Value) -> Value {
    call(svc, "list_file_index", args).await
}

#[tokio::test]
async fn the_index_lists_plain_files_and_leaves_out_health_and_the_trashed() {
    let (svc, _dir) = support::vault::service(None);
    let folder = tempfile::tempdir().unwrap();
    let vault = svc.require().unwrap();
    vault.set_up_files_folder(Some(folder.path())).unwrap();
    let a = vault.import_bytes(b"alpha", "a.txt", &plain(FileOrigin::Files)).unwrap();
    let b = vault.import_bytes(b"beta", "b.txt", &plain(FileOrigin::Files)).unwrap();
    vault.import_bytes(b"lab", "lab.txt", &plain(FileOrigin::Health)).unwrap();
    // A sealed file in a personal vault is the person's deliberate choice:
    // not the mirror's.
    let sealed = ImportOptions { encrypted: Some(true), ..ImportOptions::new(FileOrigin::Files) };
    vault.import_bytes(b"secret", "s.txt", &sealed).unwrap();

    let page = index(&svc, json!({})).await;
    assert_eq!(page["includeSealed"], json!(false), "{page}");
    let mut paths: Vec<String> = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap().to_string())
        .collect();
    paths.sort();
    assert_eq!(paths.len(), 2, "health and sealed are not mirrored: {paths:?}");
    assert!(
        paths.iter().any(|p| p.ends_with("a.txt")) && paths.iter().any(|p| p.ends_with("b.txt"))
    );

    // Even a connection that holds Health's scope is not handed Health's files.
    let both = Ctx { scopes: vec![Scope::Files, Scope::Health], ..Ctx::local() };
    let page = svc.call(both, "list_file_index", json!({})).await.unwrap();
    assert_eq!(page["rows"].as_array().unwrap().len(), 2, "{page}");

    // Paging is by id, and the last page says so.
    let first = index(&svc, json!({ "limit": 1 })).await;
    assert_eq!(first["rows"].as_array().unwrap().len(), 1);
    let next = first["next"].clone();
    assert!(!next.is_null(), "{first}");
    let rest = index(&svc, json!({ "after": next, "limit": 5 })).await;
    assert_eq!(rest["rows"].as_array().unwrap().len(), 1, "{rest}");

    // A trashed file is no longer in the index.
    call(&svc, "trash_files", json!({ "ids": [a.id.to_string()] })).await;
    let page = index(&svc, json!({})).await;
    let rows = page["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{page}");
    assert_eq!(rows[0]["id"], json!(b.id.to_string()));
}

#[tokio::test]
async fn a_replace_wins_on_the_hash_it_saw_and_conflicts_on_any_other() {
    let (svc, _dir) = support::vault::service(None);
    let folder = tempfile::tempdir().unwrap();
    let vault = svc.require().unwrap();
    vault.set_up_files_folder(Some(folder.path())).unwrap();
    let file = vault.import_bytes(b"first", "doc.txt", &plain(FileOrigin::Files)).unwrap();
    let id = file.id.to_string();

    let page = index(&svc, json!({})).await;
    let seen = page["rows"][0]["hash"].as_str().unwrap().to_string();
    assert!(!seen.is_empty(), "{page}");

    // The wrong base: refused, and the upload is still staged.
    let upload = staged(&svc, b"second, longer").await;
    let err = fails(
        &svc,
        Ctx::local(),
        "replace_file_content",
        json!({ "id": id, "upload": upload, "baseHash": "0000" }),
    )
    .await;
    assert_eq!(err.code, "conflict", "{}", err.message);
    call(&svc, "upload_status", json!({ "upload": upload })).await;

    // The right base: the same file, the new bytes.
    let entry =
        call(&svc, "replace_file_content", json!({ "id": id, "upload": upload, "baseHash": seen }))
            .await;
    assert_eq!(entry["id"], json!(id));
    assert_eq!(entry["size"], json!(14), "{entry}");
    let page = index(&svc, json!({})).await;
    assert_eq!(page["rows"][0]["size"], json!(14));
    assert_ne!(page["rows"][0]["hash"].as_str().unwrap(), seen);

    // The upload was used up.
    let err = fails(
        &svc,
        Ctx::local(),
        "replace_file_content",
        json!({ "id": id, "upload": upload, "baseHash": seen }),
    )
    .await;
    assert_eq!(err.code, codes::NOT_FOUND, "{}", err.message);
}

#[tokio::test]
async fn a_connection_without_health_may_not_replace_one_of_health_s_files() {
    let (svc, _dir) = support::vault::service(None);
    let folder = tempfile::tempdir().unwrap();
    let vault = svc.require().unwrap();
    vault.set_up_files_folder(Some(folder.path())).unwrap();
    let health = vault.import_bytes(b"lab", "lab.txt", &plain(FileOrigin::Health)).unwrap();
    let upload = staged(&svc, b"edited").await;
    let files_only = Ctx { scopes: vec![Scope::Files], ..Ctx::local() };
    let err = fails(
        &svc,
        files_only,
        "replace_file_content",
        json!({ "id": health.id.to_string(), "upload": upload, "baseHash": "" }),
    )
    .await;
    assert_eq!(err.code, codes::FORBIDDEN, "{}", err.message);
}
