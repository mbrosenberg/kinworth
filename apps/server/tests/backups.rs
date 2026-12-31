//! Automatic backups: settings, runs, retention, and downloads.

mod common;

use std::path::Path;
use std::time::Duration;

use axum::http::{header, StatusCode};
use kinworth_server::AppState;
use serde_json::{json, Value};

use common::{
    insecure_state, json_request, member_session, raw_request, setup_admin, setup_state,
    started_in, TEST_PASSWORD,
};

async fn backups(state: &AppState, method: &str, body: Option<Value>, cookie: &str) -> Value {
    let (status, view, _) = json_request(
        state.clone(),
        method,
        "/api/admin/backups",
        body,
        Some(cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{view}");
    view
}

fn files_in(dir: &Path) -> usize {
    std::fs::read_dir(dir).unwrap().count()
}

#[tokio::test]
async fn a_backup_is_written_listed_downloaded_and_restored() {
    let (dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let before = backups(&state, "GET", None, &cookie).await;
    assert_eq!(before["enabled"], true);
    assert_eq!(before["time"], "02:15");
    assert_eq!(before["timezone"], "Europe/Zurich");
    assert_eq!(before["keep"], 14);
    assert_eq!(before["lastResult"], Value::Null);
    assert_eq!(before["overdue"], false);
    assert_eq!(before["encrypted"], true);
    assert_eq!(before["backups"], json!([]));

    let after = backups(&state, "POST", None, &cookie).await;
    assert_eq!(after["lastResult"]["ok"], true, "{after}");
    let file = &after["backups"][0];
    let name = file["name"].as_str().unwrap();
    let path = dir.path().join("backups").join(name);
    let size = std::fs::metadata(&path).unwrap().len();
    assert_eq!(file["size"], size);
    assert_eq!(files_in(&dir.path().join("backups")), 1, "nothing is left");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(path.parent().unwrap()), 0o700);
    }

    let (status, bytes, headers) = raw_request(
        state,
        "GET",
        &format!("/api/admin/backups/{name}"),
        None,
        Some(&cookie),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers[header::CONTENT_TYPE], "application/x-tar");
    assert_eq!(headers[header::CACHE_CONTROL], "no-store");
    assert_eq!(
        headers[header::CONTENT_DISPOSITION],
        format!("attachment; filename=\"{name}\"")
    );
    assert_eq!(bytes, std::fs::read(&path).unwrap());

    let restored = tempfile::tempdir().unwrap();
    tar::Archive::new(bytes.as_slice())
        .unpack(restored.path())
        .unwrap();
    let state = started_in(restored.path());
    let (status, body, _) = json_request(
        state,
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn without_a_login_the_view_says_that_the_backups_are_not_encrypted() {
    let (_dir, state) = insecure_state();
    let view = backups(&state, "GET", None, "").await;
    assert_eq!(view["encrypted"], false);
}

#[tokio::test]
async fn settings_and_the_last_result_survive_a_restart() {
    let (dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let wanted = json!({ "enabled": false, "time": "4:30", "keep": 2 });
    let saved = backups(&state, "PUT", Some(wanted), &cookie).await;
    assert_eq!(saved["time"], "04:30");
    for _ in 0..3 {
        backups(&state, "POST", None, &cookie).await;
    }
    for wrong in [
        json!({ "enabled": true, "time": "04:30", "keep": 0 }),
        json!({ "enabled": true, "time": "25:00", "keep": 2 }),
    ] {
        let (status, body, _) = json_request(
            state.clone(),
            "PUT",
            "/api/admin/backups",
            Some(wrong),
            Some(&cookie),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    }
    drop(state);

    let state = started_in(dir.path());
    let (status, _, cookie) = json_request(
        state.clone(),
        "POST",
        "/api/auth/login",
        Some(json!({ "username": "admin", "password": TEST_PASSWORD })),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let cookie = common::cookie_header(&cookie.unwrap());
    let view = backups(&state, "GET", None, &cookie).await;
    assert_eq!(view["enabled"], false);
    assert_eq!(view["time"], "04:30");
    assert_eq!(view["keep"], 2);
    assert_eq!(view["lastResult"]["ok"], true);
    assert_eq!(view["backups"].as_array().unwrap().len(), 2, "{view}");
}

#[tokio::test]
async fn a_failed_backup_says_why_and_keeps_the_old_ones() {
    let (dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    backups(
        &state,
        "PUT",
        Some(json!({ "enabled": true, "time": "02:15", "keep": 1 })),
        &cookie,
    )
    .await;
    let written = backups(&state, "POST", None, &cookie).await;
    let folder = dir.path().join("backups");
    // An archive without its key file would be useless.
    let key_file = dir.path().join("kinworth.key.json");
    std::fs::rename(&key_file, dir.path().join("moved")).unwrap();
    let failed = backups(&state, "POST", None, &cookie).await;
    assert_eq!(failed["lastResult"]["ok"], false);
    assert!(!failed["lastResult"]["detail"].as_str().unwrap().is_empty());
    assert_eq!(failed["backups"], written["backups"]);
    assert_eq!(files_in(&folder), 1, "no partial file is left");

    std::fs::rename(dir.path().join("moved"), &key_file).unwrap();
    let works = backups(&state, "POST", None, &cookie).await;
    assert_eq!(works["lastResult"]["ok"], true);
    assert_eq!(works["lastResult"]["detail"], Value::Null);

    std::fs::remove_dir_all(&folder).unwrap();
    std::fs::write(&folder, "not a folder").unwrap();
    let failed = backups(&state, "POST", None, &cookie).await;
    let detail = failed["lastResult"]["detail"].as_str().unwrap();
    assert!(detail.contains("cannot write to"), "{detail}");
}

#[tokio::test]
async fn only_administrators_and_only_backups_can_be_downloaded() {
    let (dir, state) = setup_state();
    let cookie = setup_admin(&state).await;
    let view = backups(&state, "POST", None, &cookie).await;
    let name = view["backups"][0]["name"].as_str().unwrap();
    std::fs::write(dir.path().join("backups/other.tar"), "x").unwrap();
    for other in [
        "other.tar",
        "..%2Fkinworth.key.json",
        "%2Fetc%2Fpasswd",
        "kinworth-backup-20200101T000000Z.tar",
        "kinworth-backup-..%2F..%2Fledger.db.tar",
    ] {
        let uri = format!("/api/admin/backups/{other}");
        let (status, body, _) = json_request(state.clone(), "GET", &uri, None, Some(&cookie)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{other}: {body}");
        assert_eq!(body["code"], "unknown_backup", "{other}");
    }

    let (_, member) = member_session(&state, &cookie).await;
    let download = format!("/api/admin/backups/{name}");
    let settings = json!({ "enabled": false, "time": "02:15", "keep": 1 });
    for (method, uri, body) in [
        ("GET", "/api/admin/backups", None),
        ("POST", "/api/admin/backups", None),
        ("PUT", "/api/admin/backups", Some(settings)),
        ("GET", download.as_str(), None),
    ] {
        let as_member = json_request(state.clone(), method, uri, body.clone(), Some(&member)).await;
        assert_eq!(as_member.0, StatusCode::FORBIDDEN, "{method} {uri}");
        let signed_out = json_request(state.clone(), method, uri, body, None).await;
        assert_eq!(signed_out.0, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}

#[tokio::test]
async fn a_backup_waits_for_no_request_and_holds_the_last_change() {
    let (dir, encrypted) = setup_state();
    setup_admin(&encrypted).await;
    let (plain_dir, plain) = insecure_state();
    for (dir, state) in [(dir, encrypted), (plain_dir, plain)] {
        let copy = dir.path().join("copy.db");
        // A request holds the connection, and has even begun its next change.
        let ledger = state.vault.ledger().unwrap();
        let conn = ledger.lock().unwrap();
        conn.execute_batch(
            "CREATE TABLE test_rows (note TEXT); INSERT INTO test_rows VALUES ('saved');
             BEGIN IMMEDIATE; INSERT INTO test_rows VALUES ('not saved yet');",
        )
        .unwrap();
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn({
            let (vault, copy) = (state.vault.clone(), copy.clone());
            move || done.send(vault.backup_to(&copy))
        });
        finished
            .recv_timeout(Duration::from_secs(20))
            .expect("the backup waits for the request")
            .unwrap();
        conn.execute_batch("COMMIT").unwrap();

        let copied = if state.vault.insecure() {
            kinworth_core::open_path(&copy).unwrap()
        } else {
            let dek = state.vault.export_active_dek().unwrap();
            let key = kinworth_core::MasterKey::from_bytes(dek.as_slice().try_into().unwrap());
            assert!(!kinworth_core::is_plaintext_sqlite(&copy).unwrap());
            kinworth_core::open_path_with_key(&copy, &key).unwrap()
        };
        let check: String = copied
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .unwrap();
        assert_eq!(check, "ok");
        let notes: String = copied
            .query_row("SELECT group_concat(note) FROM test_rows", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(notes, "saved");
    }
}
