use cognitive_core::drive::*;
use cognitive_core::heart::HeartEngine;
use cognitive_core::state_backup;
use cognitive_core::sync::*;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};

const NOW: i64 = 1798117200; // 2026-12-24T13:00:00Z

#[derive(Default)]
struct RecordingTransport {
    requests: Vec<HttpRequest>,
    responses: VecDeque<HttpResponse>,
}
impl RecordingTransport {
    fn with(responses: Vec<(u16, Vec<u8>)>) -> Self {
        Self {
            requests: vec![],
            responses: responses
                .into_iter()
                .map(|(status, body)| HttpResponse { status, body })
                .collect(),
        }
    }
}
impl HttpTransport for RecordingTransport {
    fn execute(&mut self, req: &HttpRequest) -> Result<HttpResponse, String> {
        self.requests.push(req.clone());
        Ok(self.responses.pop_front().unwrap_or(HttpResponse {
            status: 200,
            body: b"{}".to_vec(),
        }))
    }
}
fn write_state(dir: &Path, heart: &str) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("heart_state.json"), heart).unwrap();
    std::fs::write(dir.join("mood_history.jsonl"), "{\"timestamp_utc\":\"2026-12-24T10:00:00+00:00\",\"pad\":{\"P\":0.5,\"A\":0.2,\"D\":0.1},\"energy\":0.8,\"emotional_nuance\":\"Calm\"}\n").unwrap();
    let conn = rusqlite::Connection::open(dir.join("cognitive_memory.db")).unwrap();
    conn.execute_batch("CREATE TABLE t(x); INSERT INTO t VALUES('episode-fixture');")
        .unwrap();
}
fn count_files(dir: &Path) -> usize {
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            n += if e.path().is_dir() {
                count_files(&e.path())
            } else {
                1
            };
        }
    }
    n
}

#[test]
fn sha256_vectors() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

#[test]
fn oauth_valid_expired_refresh_and_invalid_grant() {
    // valid: no network
    let mut t = RecordingTransport::default();
    let info =
        json!({"access_token":"a1","refresh_token":"r1","expiry":"2026-12-24T14:00:00+00:00"});
    assert_eq!(oauth_access_token(&mut t, &info, None, NOW).unwrap(), "a1");
    assert!(t.requests.is_empty());
    // expired: refresh + write-back preserves refresh token
    let tmp = tempfile::tempdir().unwrap();
    let token_path = tmp.path().join("token.json");
    let mut t = RecordingTransport::with(vec![(
        200,
        serde_json::to_vec(&json!({"access_token":"a2","expires_in":3600})).unwrap(),
    )]);
    let info = json!({"access_token":"old","refresh_token":"r1","client_id":"cid",
        "client_secret":"csecret","expiry":"2026-12-24T12:00:00+00:00"});
    assert_eq!(
        oauth_access_token(&mut t, &info, Some(&token_path), NOW).unwrap(),
        "a2"
    );
    let body = String::from_utf8_lossy(&t.requests[0].body).to_string();
    assert!(body.contains("grant_type=refresh_token"));
    let saved: Value =
        serde_json::from_str(&std::fs::read_to_string(&token_path).unwrap()).unwrap();
    assert_eq!(saved["access_token"], "a2");
    assert_eq!(saved["refresh_token"], "r1");
    assert_eq!(saved["expiry"], "2026-12-24T14:00:00+00:00");
    // invalid_grant (expired/revoked token): sanitized error, no secret leak
    let mut t = RecordingTransport::with(vec![(
        400,
        serde_json::to_vec(&json!({"error":"invalid_grant"})).unwrap(),
    )]);
    let err = oauth_access_token(&mut t, &info, None, NOW).unwrap_err();
    assert!(err.contains("invalid_grant"));
    assert!(!err.contains("csecret") && !err.contains("r1"));
}

#[test]
fn service_account_jwt_rs256() {
    use rsa::pkcs8::{EncodePrivateKey, LineEnding};
    // Ephemeral key generated at test time — no key material in the repo.
    let key = rsa::RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 2048).unwrap();
    let pem = key.to_pkcs8_pem(LineEnding::LF).unwrap();
    let pem = pem.as_str();
    let mut t = RecordingTransport::with(vec![(
        200,
        serde_json::to_vec(&json!({"access_token":"sa-token"})).unwrap(),
    )]);
    let info = json!({"client_email":"svc@example.iam.gserviceaccount.com","private_key":pem,
        "token_uri":"https://oauth2.googleapis.com/token"});
    assert_eq!(
        service_account_access_token(&mut t, &info, NOW).unwrap(),
        "sa-token"
    );
    let body = String::from_utf8_lossy(&t.requests[0].body).to_string();
    assert!(body.contains("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer"));
    // verify JWT signature + claims
    let assertion = body.split("assertion=").nth(1).unwrap().replace("%2E", ".");
    let parts: Vec<&str> = assertion.split('.').collect();
    assert_eq!(parts.len(), 3);
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    assert_eq!(claims["iss"], "svc@example.iam.gserviceaccount.com");
    assert_eq!(claims["scope"], "https://www.googleapis.com/auth/drive");
    assert_eq!(
        claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
        3600
    );
    let sig = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    let digest =
        <sha2::Sha256 as sha2::Digest>::digest(format!("{}.{}", parts[0], parts[1]).as_bytes());
    rsa::RsaPublicKey::from(&key)
        .verify(rsa::Pkcs1v15Sign::new::<sha2::Sha256>(), &digest, &sig)
        .unwrap();
}

#[test]
fn drive_http_requests() {
    let mut t = RecordingTransport::with(vec![
        (
            200,
            serde_json::to_vec(&json!({"files":[{"id":"f1","name":"a"}],"nextPageToken":"p2"}))
                .unwrap(),
        ),
        (
            200,
            serde_json::to_vec(&json!({"files":[{"id":"f2","name":"b"}]})).unwrap(),
        ),
        (200, serde_json::to_vec(&json!({"id":"folder1"})).unwrap()),
        (200, serde_json::to_vec(&json!({"id":"new1"})).unwrap()),
        (200, serde_json::to_vec(&json!({"id":"new1"})).unwrap()),
        (200, b"file-bytes".to_vec()),
    ]);
    // move transport into client via wrapper that shares recording through client field
    let mut client = DriveHttpClient::new(RecordingTransport::default(), "tok".into());
    client.transport = std::mem::take(&mut t);
    let files = client.list_files("name = 'x' and trashed = false").unwrap();
    assert_eq!(files.len(), 2);
    assert!(client.transport.requests[1].url.contains("pageToken=p2"));
    assert_eq!(
        client.create_folder("live_state", Some("root1")).unwrap(),
        "folder1"
    );
    assert_eq!(
        client
            .upload(
                "heart_state.json",
                "folder1",
                "application/json",
                b"{}",
                None
            )
            .unwrap(),
        "new1"
    );
    let up = &client.transport.requests[3];
    assert_eq!(up.method, "POST");
    assert!(up.url.contains("uploadType=multipart"));
    assert!(up
        .headers
        .iter()
        .any(|(k, v)| k == "Content-Type" && v.starts_with("multipart/related")));
    assert!(String::from_utf8_lossy(&up.body).contains("\"parents\":[\"folder1\"]"));
    client
        .upload(
            "heart_state.json",
            "folder1",
            "application/json",
            b"{\"x\":1}",
            Some("new1"),
        )
        .unwrap();
    assert_eq!(client.transport.requests[4].method, "PATCH");
    assert_eq!(client.download("new1").unwrap(), b"file-bytes");
    assert!(client.transport.requests[5].url.contains("alt=media"));
    assert!(client.transport.requests.iter().all(|r| r
        .headers
        .iter()
        .any(|(k, v)| k == "Authorization" && v.starts_with("Bearer "))));
}

#[test]
fn q6_folder_mock_push_pull_rerun_skip() {
    let tmp = tempfile::tempdir().unwrap();
    let remote = tmp.path().join("remote");
    let state_a = tmp.path().join("a");
    write_state(&state_a, "{\"total_turns\":7}");
    let mut bridge = DriveSyncBridge::with_api(
        state_a.clone(),
        "dev-a".into(),
        Some(Box::new(FolderDriveApi::new(remote.clone()))),
    );
    bridge.now_override = Some(NOW);
    let r1 = sync_state(&mut bridge, "push");
    assert_eq!(r1["status"], "pushed", "{r1}");
    let files_after_first = count_files(&remote);
    assert!(remote
        .join("ai_cognitive_system/live_state/heart_state.json")
        .exists());
    assert!(remote
        .join("ai_cognitive_system/live_state/sync_meta.json")
        .exists());
    // re-run push: update in place, no duplicates
    bridge.now_override = Some(NOW + 60);
    assert_eq!(sync_state(&mut bridge, "push")["status"], "pushed");
    assert_eq!(count_files(&remote), files_after_first);
    // pull into empty state B
    let state_b = tmp.path().join("b");
    std::fs::create_dir_all(&state_b).unwrap();
    let mut bridge_b = DriveSyncBridge::with_api(
        state_b.clone(),
        "dev-b".into(),
        Some(Box::new(FolderDriveApi::new(remote.clone()))),
    );
    bridge_b.now_override = Some(NOW + 120);
    let pulled = sync_state(&mut bridge_b, "pull");
    assert_eq!(pulled["status"], "pulled", "{pulled}");
    assert_eq!(
        std::fs::read_to_string(state_b.join("heart_state.json")).unwrap(),
        "{\"total_turns\":7}"
    );
    let conn = rusqlite::Connection::open(state_b.join("cognitive_memory.db")).unwrap();
    let x: String = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(x, "episode-fixture");
    // re-run pull: already current, nothing changes
    let again = sync_state(&mut bridge_b, "pull");
    assert_eq!(again["status"], "already_current_or_offline");
    assert_eq!(again["restored"], false);
    // workspace md: upload then skip unchanged, changed re-uploads
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(ws.join("memory")).unwrap();
    std::fs::write(ws.join("MEMORY.md"), "# mem\n").unwrap();
    std::fs::write(ws.join("memory/2026-12-24.md"), "daily\n").unwrap();
    std::fs::write(ws.join("README.md"), "not whitelisted\n").unwrap();
    let s1 = bridge.sync_workspace_markdown(Some(ws.to_str().unwrap()), None);
    assert_eq!(s1["uploaded_md_count"], 2, "{s1}");
    let s2 = bridge.sync_workspace_markdown(Some(ws.to_str().unwrap()), None);
    assert_eq!(s2["uploaded_md_count"], 0);
    assert_eq!(s2["skipped_unchanged_count"], 2);
    std::fs::write(ws.join("MEMORY.md"), "# mem v2\n").unwrap();
    let s3 = bridge.sync_workspace_markdown(
        Some(ws.to_str().unwrap()),
        Some(&["insight baru".to_string()]),
    );
    assert_eq!(s3["uploaded_md_count"], 1);
    assert!(std::fs::read_to_string(ws.join("MEMORY.md"))
        .unwrap()
        .contains("insight baru"));
}

#[test]
fn offline_sync_state_no_throw() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    write_state(&state, "{\"total_turns\":3}");
    std::fs::write(
        state.join("sync_meta.json"),
        "{\"last_sync_utc\":\"2026-12-24T10:00:00+00:00\"}",
    )
    .unwrap();
    let mut bridge = DriveSyncBridge::with_api(state.clone(), "dev".into(), None);
    bridge.now_override = Some(NOW);
    assert_eq!(sync_state(&mut bridge, "status")["status"], "ok");
    let push = sync_state(&mut bridge, "push");
    assert_eq!(push["status"], "push_failed_or_offline");
    assert_eq!(push["drive_connected"], false);
    // attempt recorded, last_sync_utc NOT falsified
    let meta: Value =
        serde_json::from_str(&std::fs::read_to_string(state.join("sync_meta.json")).unwrap())
            .unwrap();
    assert_eq!(meta["last_sync_utc"], "2026-12-24T10:00:00+00:00");
    assert!(meta.get("last_attempt_utc").is_some());
    assert_eq!(
        sync_state(&mut bridge, "pull")["status"],
        "already_current_or_offline"
    );
    assert_eq!(
        sync_state(&mut bridge, "snapshot")["status"],
        "snapshot_created"
    );
    std::fs::write(state.join("heart_state.json"), "{\"total_turns\":99}").unwrap();
    assert_eq!(sync_state(&mut bridge, "restore")["status"], "restored");
    assert_eq!(
        std::fs::read_to_string(state.join("heart_state.json")).unwrap(),
        "{\"total_turns\":3}"
    );
    let bad = sync_state(&mut bridge, "bogus");
    assert_eq!(bad["status"], "error");
    assert_eq!(
        bad["message"],
        "invalid action: use status|push|pull|snapshot|restore"
    );
    // md sync offline
    let ws = tmp.path().join("ws");
    std::fs::create_dir_all(&ws).unwrap();
    assert_eq!(
        bridge.sync_workspace_markdown(Some(ws.to_str().unwrap()), None)["reason"],
        "drive_offline"
    );
}

#[test]
fn state_backup_snapshot_restore() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    write_state(&state, "{\"v\":1}");
    let backups = tmp.path().join("backups");
    let snap = state_backup::snapshot_state_at(&state, Some(&backups), "20261224T130000000001");
    assert_eq!(snap["ok"], true, "{snap}");
    assert_eq!(snap["files"].as_array().unwrap().len(), 3);
    // only_if_missing: local present -> no-op
    let r = state_backup::restore_latest_snapshot(&state, Some(&backups), true);
    assert_eq!(r["reason"], "local_state_present");
    // cold start: empty dir restores, DB rows intact via backup API copy
    let cold = tmp.path().join("cold");
    let r = state_backup::restore_latest_snapshot(&cold, Some(&backups), true);
    assert_eq!(r["ok"], true, "{r}");
    let conn = rusqlite::Connection::open(cold.join("cognitive_memory.db")).unwrap();
    let x: String = conn.query_row("SELECT x FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(x, "episode-fixture");
    // corrupt latest.json -> falls back to newest snapshot-* dir
    std::fs::write(backups.join("latest.json"), "not json").unwrap();
    let cold2 = tmp.path().join("cold2");
    assert_eq!(
        state_backup::restore_latest_snapshot(&cold2, Some(&backups), true)["ok"],
        true
    );
    // no snapshot
    let empty = tmp.path().join("empty");
    assert_eq!(
        state_backup::restore_latest_snapshot(&cold2, Some(&empty), false)["reason"],
        "no_snapshot"
    );
}

#[test]
fn configure_persona_and_resources() {
    let tmp = tempfile::tempdir().unwrap();
    let state = tmp.path().join("state");
    write_state(&state, "{}");
    let remote = tmp.path().join("remote");
    let mut bridge = DriveSyncBridge::with_api(
        state.clone(),
        "dev".into(),
        Some(Box::new(FolderDriveApi::new(remote.clone()))),
    );
    bridge.now_override = Some(NOW);
    let mut heart = HeartEngine::new(state.join("heart_state.json"), 20);
    let before = (
        format!("{:?}", heart.state.attachment_style),
        heart.state.pad_baseline.clone(),
        heart.state.emotional_inertia_pi1,
    );
    // all None = keep
    let r = configure_persona(&mut heart, &mut bridge, None, None, None, None, None);
    assert_eq!(r["status"], "persona_updated");
    assert_eq!(r["attachment_style"], before.0);
    assert_eq!(heart.state.pad_baseline, before.1);
    assert_eq!(heart.state.emotional_inertia_pi1, before.2);
    // invalid style: exact Python error, no mutation
    let r = configure_persona(
        &mut heart,
        &mut bridge,
        Some("Clingy"),
        Some(0.9),
        None,
        None,
        Some(0.5),
    );
    assert_eq!(r["status"], "error");
    assert_eq!(r["message"], "invalid attachment_style: 'Clingy'");
    assert_eq!(heart.state.pad_baseline, before.1);
    // valid + clamps (baseline [-1,1], inertia [0.05,0.90]); push without DB
    let r = configure_persona(
        &mut heart,
        &mut bridge,
        Some("Secure"),
        Some(2.0),
        None,
        Some(-2.0),
        Some(5.0),
    );
    assert_eq!(r["attachment_style"], "Secure");
    assert_eq!(r["pad_baseline"]["P"], 1.0);
    assert_eq!(r["pad_baseline"]["D"], -1.0);
    assert_eq!(r["emotional_inertia_pi1"], 0.90);
    assert_eq!(r["gdrive_synced"], true);
    assert!(remote
        .join("ai_cognitive_system/live_state/heart_state.json")
        .exists());
    assert!(!remote
        .join("ai_cognitive_system/live_state/cognitive_memory.db")
        .exists());
    // resources
    let current = resource_state_current(&mut heart);
    let keys: Vec<&String> = current.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        [
            "version",
            "detail_level",
            "energy",
            "pad",
            "mood_octant",
            "emotional_nuance",
            "relationship",
            "circadian",
            "drives",
            "user_state",
            "tone_instruction",
            "bubble_style",
            "total_turns",
            "is_resting"
        ]
    );
    assert_eq!(current["detail_level"], "compact");
    let daily = resource_mood_daily(&bridge);
    assert_eq!(daily["total_entries"], 1);
    assert_eq!(daily["days"][0]["date"], "2026-12-24");
}

fn _unused(_p: PathBuf) {}
