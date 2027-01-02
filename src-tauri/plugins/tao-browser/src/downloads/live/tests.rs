use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};
use std::{
    fs,
    time::{Duration, Instant},
};

const SITE: &str = "https://example.org/qualified.bin";
const FULL: &[u8] = b"abcdefgh";

fn owner() -> Owner {
    Owner {
        host: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        window: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        generation: Uuid::new_v4(),
        route_revision: 4,
    }
}

fn begin(id: u32) -> Value {
    json!({"event":"begin","id":id,"original":SITE,"address":SITE,"received":0,"total":8,
        "digest":format!("sha-256=:{}:", STANDARD.encode(Sha256::digest(FULL))),"tag":"\"v1\""})
}

fn emit(connection: &Connection, value: Value) {
    connection
        .event(&serde_json::to_vec(&value).unwrap())
        .unwrap();
}

fn control(registry: &Registry, actor: &Owner, action: Action) -> Operation {
    let snapshot = registry.snapshot(&actor.identity.to_string());
    let task = &snapshot[0];
    Operation {
        host_instance: actor.host,
        identity_id: actor.identity,
        id: serde_json::from_value(task["id"].clone()).unwrap(),
        revision: task["revision"].as_u64().unwrap(),
        operation: action,
    }
}

fn stage(connection: &Connection, event: Value) -> PathBuf {
    emit(connection, event);
    let payload = connection.pending().unwrap().unwrap();
    assert_eq!(&payload[..6], &command(b'B', 1));
    let path = PathBuf::from(std::str::from_utf8(&payload[6..]).unwrap());
    assert_eq!(path.file_name().unwrap(), "response.bin");
    assert!(!path.exists());
    path
}

fn attach(registry: &mut Registry, data: &Path, actor: &Owner) -> Connection {
    let mut page = registry.attach(data, actor);
    page.activate().unwrap();
    page
}

fn prefix(registry: &mut Registry, data: &Path, actor: &Owner) -> Connection {
    let page = attach(registry, data, actor);
    let file = stage(&page, begin(1));
    fs::write(&file, &FULL[..3]).unwrap();
    emit(
        &page,
        json!({"event":"receiving","id":1,"received":3,"total":8}),
    );
    let mut wrong = control(registry, actor, Action::Pause);
    wrong.identity_id = Uuid::new_v4();
    assert_eq!(registry.control(wrong), Err("download-owner"));
    let stale = control(registry, actor, Action::Cancel);
    registry
        .control(control(registry, actor, Action::Pause))
        .unwrap();
    assert_eq!(registry.control(stale), Err("download-stale"));
    assert_eq!(page.pending().unwrap(), Some(command(b'P', 1)));
    emit(
        &page,
        json!({"event":"paused","id":1,"received":3,"total":8}),
    );
    assert_eq!(registry.active_count(&actor.identity.to_string()), 0);
    assert_eq!(
        registry.snapshot(&actor.identity.to_string())[0]["phase"],
        "paused"
    );
    page
}

fn replay(connection: &Connection, code: u8, payload: &[u8]) {
    let mut body = vec![b'X'];
    body.extend_from_slice(&(replay::BASE + 1).to_le_bytes());
    body.push(code);
    body.extend_from_slice(payload);
    connection.event(&body).unwrap();
}

fn headers(status: u16) -> Vec<u8> {
    serde_json::to_vec(&json!({"status":status,"range":"bytes 3-7/8","length":"5",
        "tag":"\"v1\"","encoding":""}))
    .unwrap()
}

#[test]
fn private_envelope_never_sends_url_or_path_to_renderer_and_rejects_wrong_surface() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().canonicalize().unwrap();
    let mut registry = Registry::default();
    let actor = owner();
    let page = attach(&mut registry, &data, &actor);
    let other = attach(
        &mut registry,
        &data,
        &Owner {
            surface: Uuid::new_v4(),
            ..actor.clone()
        },
    );
    let file = stage(&page, begin(1));
    emit(&other, begin(2));
    assert_eq!(other.pending().unwrap().unwrap(), command(b'C', 2));
    let state = registry.snapshot(&actor.identity.to_string());
    assert_eq!(state.as_array().unwrap().len(), 1);
    assert_eq!(state[0]["name"], "https://example.org");
    for secret in ["response.bin", "qualified.bin", "v1", "digest", "original-"] {
        assert!(!state.to_string().contains(secret));
    }
    let progress = json!({"event":"receiving","id":1,"received":1,"total":8});
    assert!(
        other
            .event(&serde_json::to_vec(&progress).unwrap())
            .is_err()
    );
    emit(&page, progress);
    assert_eq!(registry.active_count(&actor.identity.to_string()), 1);
    registry
        .control(control(&registry, &actor, Action::Cancel))
        .unwrap();
    assert_eq!(page.pending().unwrap().unwrap(), command(b'C', 1));
    emit(
        &page,
        json!({"event":"cancelled","id":1,"received":1,"total":8}),
    );
    assert_eq!(registry.snapshot(&actor.identity.to_string()), json!([]));
    assert!(!file.parent().unwrap().exists());
}

#[test]
fn explicit_rebind_requires_the_same_identity_and_revalidates_206_and_digest_after_restart() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().canonicalize().unwrap();
    let actor = owner();
    let mut prior = Registry::default();
    drop(prefix(&mut prior, &data, &actor));
    drop(prior);
    let mut registry = Registry::default();
    let next = Owner {
        host: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        route_revision: 5,
        ..actor.clone()
    };
    let page = attach(&mut registry, &data, &next);
    assert_eq!(page.pending().unwrap(), None);
    emit(&page, begin(2));
    assert_eq!(page.pending().unwrap(), Some(command(b'C', 2)));
    let snapshot = || registry.snapshot(&actor.identity.to_string())[0].clone();
    assert_eq!(snapshot()["phase"], "paused");
    assert_eq!(snapshot()["received"], 3);
    assert_eq!(page.pending().unwrap(), None);
    registry
        .control(control(&registry, &next, Action::Resume))
        .unwrap();
    let payload = page.pending().unwrap().unwrap();
    assert_eq!(&payload[..6], &command(b'N', replay::BASE + 1));
    let request: Value = serde_json::from_slice(&payload[6..]).unwrap();
    assert_eq!(
        request,
        json!({"address":SITE, "tag":"\"v1\"","range":"bytes=3-"})
    );
    replay(&page, b'H', &headers(206));
    replay(&page, b'B', &FULL[3..]);
    replay(&page, b'T', &[]);
    assert_eq!(snapshot()["phase"], "ready");
    assert_eq!(snapshot()["received"], 8);
    let query = control(&registry, &next, Action::Cancel);
    registry
        .publish(Publish {
            host_instance: next.host,
            identity_id: next.identity,
            id: query.id,
            revision: query.revision,
            destination: None,
        })
        .unwrap();
    let conflict = data.join("existing");
    fs::write(&conflict, b"preserve").unwrap();
    assert!(
        registry
            .publish(Publish {
                host_instance: next.host,
                identity_id: next.identity,
                id: query.id,
                revision: query.revision,
                destination: Some(conflict.clone())
            })
            .is_err()
    );
    assert_eq!(fs::read(conflict).unwrap(), b"preserve");
    assert_eq!(snapshot()["phase"], "ready");
    let destination = data.join("published");
    registry
        .publish(Publish {
            host_instance: next.host,
            identity_id: next.identity,
            id: query.id,
            revision: query.revision,
            destination: Some(destination.clone()),
        })
        .unwrap();
    assert_eq!(fs::read(destination).unwrap(), FULL);
    assert_eq!(snapshot()["phase"], "published");
    let repeated = stage(&page, begin(1));
    assert!(repeated.parent().unwrap().is_dir());
}

#[test]
fn a_full_http_response_cannot_be_appended_to_a_prefix_on_the_new_route() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().canonicalize().unwrap();
    let actor = owner();
    let mut registry = Registry::default();
    drop(prefix(&mut registry, &data, &actor));
    let next = Owner {
        surface: Uuid::new_v4(),
        route_revision: 5,
        ..actor
    };
    let page = attach(&mut registry, &data, &next);
    registry
        .control(control(&registry, &next, Action::Resume))
        .unwrap();
    assert_eq!(page.pending().unwrap().unwrap()[1], b'N');
    replay(&page, b'H', &headers(200));
    assert_eq!(
        page.pending().unwrap(),
        Some(command(b'C', replay::BASE + 1))
    );
    replay(&page, b'B', FULL);
    replay(&page, b'C', &[]);
    let state = registry.snapshot(&next.identity.to_string());
    assert_eq!(state[0]["phase"], "failed");
    assert_eq!(state[0]["received"], 3);
    assert_eq!(state[0]["restartRequired"], true);
    assert!(
        registry
            .control(control(&registry, &next, Action::Resume))
            .is_err()
    );
    registry
        .control(control(&registry, &next, Action::Restart))
        .unwrap();
    assert_eq!(registry.snapshot(&next.identity.to_string()), json!([]));
}

#[test]
fn ordinary_sites_can_save_the_live_response_without_granting_cross_origin_local_replay() {
    let origin = "https://localhost:9443/image.bin";
    let digest = || Some(begin(1)["digest"].as_str().unwrap().into());
    let live = |first: &str, last: &str| {
        replay::Source::new(
            first.into(),
            last.into(),
            Some("\"v1\"".into()),
            digest(),
            Some(8),
        )
    };
    assert!(live(origin, origin).unwrap().tag.is_none());
    assert!(
        live(origin, "https://localhost:9443/renamed.bin")
            .unwrap()
            .tag
            .is_none()
    );
    assert!(live(origin, "https://localhost:9444/other.bin").is_err());
    assert!(live(SITE, origin).is_err());
    assert!(live(origin, SITE).is_err());
    assert!(live(SITE, "https://storage.googleapis.com/image.bin").is_ok());
}

#[test]
fn unsafe_requests_never_create_replay_authority_and_final_bytes_are_verified() {
    for address in [
        "http://example.org/one",
        "https://example.org/?secret=1",
        "https://example.org/#one",
    ] {
        let source = replay::Source::new(
            address.into(),
            address.into(),
            Some("\"v1\"".into()),
            Some(begin(1)["digest"].as_str().unwrap().into()),
            Some(8),
        )
        .unwrap();
        assert!(source.tag.is_none());
    }
    let root = tempfile::tempdir().unwrap();
    let data = root.path().canonicalize().unwrap();
    let mut registry = Registry::default();
    let actor = owner();
    let page = attach(&mut registry, &data, &actor);
    let mut event = begin(1);
    event["address"] = "https://127.0.0.1/x".into();
    emit(&page, event);
    assert_eq!(page.pending().unwrap(), Some(command(b'C', 1)));
    let file = stage(&page, begin(1));
    fs::write(&file, b"replaced").unwrap();
    emit(
        &page,
        json!({"event":"complete","id":1,"received":8,"total":8}),
    );
    let until = Instant::now() + Duration::from_secs(3);
    let state = loop {
        let state = registry.snapshot(&actor.identity.to_string());
        if state[0]["phase"] != "verifying" {
            break state;
        }
        assert!(Instant::now() < until);
        thread::yield_now();
    };
    assert_eq!(state[0]["phase"], "failed");
    assert!(!file.exists());
}

#[test]
fn opening_and_closing_pages_cannot_accept_a_queued_resume() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().canonicalize().unwrap();
    let actor = owner();
    let mut registry = Registry::default();
    drop(prefix(&mut registry, &data, &actor));
    let mut candidate = registry.attach(&data, &actor);
    let action = || control(&registry, &actor, Action::Resume);
    assert_eq!(registry.control(action()), Err("download-owner"));
    assert_eq!(candidate.pending().unwrap(), None);
    candidate.activate().unwrap();
    candidate.deactivate().unwrap();
    assert_eq!(registry.control(action()), Err("download-owner"));
    assert_eq!(
        candidate.pending().unwrap_err().to_string(),
        "browser-download-closed"
    );
    registry.forget(&actor.identity.to_string());
    assert_eq!(registry.snapshot(&actor.identity.to_string()), json!([]));
}
