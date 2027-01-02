use super::*;
use crate::{Access, ObjectStore};
use axum::{
    Router,
    body::Bytes,
    extract::{Multipart, Path as RoutePath, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use uuid::Uuid;

#[derive(Default)]
struct Server {
    files: Vec<(String, Vec<Vec<u8>>)>,
    pending: Vec<(String, Option<String>, Vec<u8>)>,
    parts: Vec<usize>,
    ranges: Vec<String>,
    ignore_versions: bool,
    lose_ack: bool,
    fail_part: bool,
    bad_range: bool,
}
type Shared = Arc<Mutex<Server>>;
type Params = HashMap<String, String>;
type Json = axum::Json<serde_json::Value>;

struct Credentials(AtomicUsize);

#[async_trait]
impl Authorization for Credentials {
    async fn token(&self, rejected: Option<&str>, _: &Context) -> Result<Zeroizing<String>> {
        if rejected.is_some() {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        Ok(Zeroizing::new(
            if self.0.load(Ordering::SeqCst) > 0 {
                "fresh"
            } else {
                "expired"
            }
            .to_owned(),
        ))
    }
}

fn ok(data: serde_json::Value) -> Json {
    axum::Json(json!({"code":0,"data":data}))
}

async fn list(
    State(server): State<Shared>,
    Query(params): Query<Params>,
    headers: HeaderMap,
) -> Response {
    if headers["authorization"] != "Bearer fresh" {
        return (
            StatusCode::UNAUTHORIZED,
            axum::Json(json!({"code":99991663})),
        )
            .into_response();
    }
    assert_eq!(params["folder_token"], "root");
    let start = params["page_token"].parse().unwrap_or(0usize);
    let state = server.lock().unwrap();
    let files:Vec<_>=state.files.iter().enumerate().skip(start).take(1).map(|(i,(k,_))|json!({"name":k,"token":i.to_string(),"type":"file","parent_token":"root"})).collect();
    ok(json!({"files":files,"has_more":start+1<state.files.len(),"next_page_token":(start+1).to_string()})).into_response()
}

fn store(server: &mut Server, name: String, token: Option<String>, bytes: Vec<u8>) -> Response {
    let index = if let Some(t) = token {
        t.parse().unwrap()
    } else {
        server.files.push((name, Vec::new()));
        server.files.len() - 1
    };
    let versions = &mut server.files[index].1;
    versions.push(bytes);
    if std::mem::take(&mut server.lose_ack) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    ok(json!({"file_token":index.to_string(),"version":versions.len().to_string()})).into_response()
}

async fn fields(mut form: Multipart) -> (Params, Bytes) {
    let mut params = Params::new();
    let mut bytes = Bytes::new();
    while let Some(field) = form.next_field().await.unwrap() {
        let key = field.name().unwrap().to_string();
        if key == "file" {
            bytes = field.bytes().await.unwrap()
        } else {
            params.insert(key, field.text().await.unwrap());
        }
    }
    assert_eq!(params["size"], bytes.len().to_string());
    (params, bytes)
}

async fn upload(State(server): State<Shared>, form: Multipart) -> Response {
    let (mut p, bytes) = fields(form).await;
    assert_eq!(p["parent_node"], "root");
    store(
        &mut server.lock().unwrap(),
        p.remove("file_name").unwrap(),
        p.remove("file_token"),
        bytes.to_vec(),
    )
}

async fn prepare(State(server): State<Shared>, axum::Json(data): Json) -> Json {
    let mut s = server.lock().unwrap();
    let id = s.pending.len();
    let size = data["size"].as_u64().unwrap();
    s.pending.push((
        data["file_name"].as_str().unwrap().into(),
        data["file_token"].as_str().map(str::to_owned),
        Vec::new(),
    ));
    ok(json!({"upload_id":id.to_string(),"block_size":4,"block_num":size.div_ceil(4)}))
}

async fn part(State(server): State<Shared>, form: Multipart) -> Response {
    let (p, bytes) = fields(form).await;
    let mut s = server.lock().unwrap();
    let seq = p["seq"].parse::<usize>().unwrap();
    if seq == 1 && std::mem::take(&mut s.fail_part) {
        return StatusCode::BAD_GATEWAY.into_response();
    }
    let buffer = &mut s.pending[p["upload_id"].parse::<usize>().unwrap()].2;
    assert_eq!(buffer.len(), seq * 4);
    buffer.extend_from_slice(&bytes);
    s.parts.push(seq);
    ok(json!({})).into_response()
}

async fn finish(State(server): State<Shared>, axum::Json(data): Json) -> Response {
    let mut s = server.lock().unwrap();
    let (key, token, bytes) = s.pending[data["upload_id"]
        .as_str()
        .unwrap()
        .parse::<usize>()
        .unwrap()]
    .clone();
    store(&mut s, key, token, bytes)
}

async fn download(
    State(server): State<Shared>,
    RoutePath(id): RoutePath<usize>,
    Query(p): Query<Params>,
    headers: HeaderMap,
) -> Response {
    let mut s = server.lock().unwrap();
    let versions = &s.files[id].1;
    let index = p
        .get("version")
        .filter(|_| !s.ignore_versions)
        .map(|v| v.parse::<usize>().unwrap())
        .unwrap_or(versions.len());
    let bytes = versions[index - 1].clone();
    if let Some(range) = headers.get("range") {
        let range = range.to_str().unwrap().to_owned();
        let start = range[6..range.len() - 1].parse::<usize>().unwrap();
        s.ranges.push(range);
        let end = bytes.len() - 1;
        let label = if s.bad_range { 0 } else { start };
        return (
            StatusCode::PARTIAL_CONTENT,
            [(
                "content-range",
                format!("bytes {label}-{end}/{}", bytes.len()),
            )],
            bytes[start..].to_vec(),
        )
            .into_response();
    }
    bytes.into_response()
}

async fn setup() -> (Arc<Feishu>, Shared, tempfile::TempDir, Arc<Credentials>) {
    let s = Shared::default();
    let app = Router::new()
        .route("/files", get(list))
        .route("/files/upload_all", post(upload))
        .route("/files/upload_prepare", post(prepare))
        .route("/files/upload_part", post(part))
        .route("/files/upload_finish", post(finish))
        .route("/files/{id}/download", get(download))
        .with_state(s.clone());
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dir = tempfile::tempdir().unwrap();
    let auth = Arc::new(Credentials(AtomicUsize::new(0)));
    let mut drive = Feishu::new(
        Client::builder().no_proxy().build().unwrap(),
        auth.clone(),
        "root".into(),
        dir.path(),
    )
    .await
    .unwrap();
    drive.base = format!("http://{}", socket.local_addr().unwrap());
    drive.small_limit = 64;
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    (Arc::new(drive), s, dir, auth)
}

#[tokio::test]
async fn drive_pagination_refresh_reconcile_and_multipart_checkpoint() {
    let (drive, s, dir, auth) = setup().await;
    let ctx = Context::default();
    let store = ObjectStore::bind(drive.clone(), Uuid::new_v4(), dir.path(), Access::Append)
        .await
        .unwrap();
    let path = dir.path().join("source");
    s.lock().unwrap().lose_ack = true;
    for (key, bytes) in [("small", vec![1, 2, 0]), ("large", vec![0; 65])] {
        std::fs::write(&path, &bytes).unwrap();
        let input = Upload {
            operation: Uuid::new_v4(),
            fingerprint: Fingerprint::of_bytes(&bytes),
            path: &path,
        };
        if key == "large" {
            s.lock().unwrap().fail_part = true;
            assert_eq!(store.append(key, &input, &ctx).await, Err(Error::Unknown));
        }
        store.append(key, &input, &ctx).await.unwrap();
        assert_eq!(
            store.read(key, 99, &ctx).await.unwrap().1,
            input.fingerprint
        );
    }
    assert_eq!(auth.0.load(Ordering::SeqCst), 1);
    assert_eq!(store.list("", &ctx).await.unwrap(), ["large", "small"]);
    let state = s.lock().unwrap();
    assert_eq!(state.files.len(), 2);
    assert_eq!(state.parts, (0..17).collect::<Vec<_>>());
}

#[tokio::test]
async fn historic_probe_rejects_ignored_version_and_never_implies_retention() {
    let (drive, s, _dir, _) = setup().await;
    let ctx = Context::default();
    for multipart in [false, true] {
        let probe = drive.probe_versions(multipart, &ctx).await.unwrap();
        assert!(
            probe.historical_bytes
                && probe.current_unchanged
                && probe.distinct_versions
                && probe.same_file
        );
    }
    s.lock().unwrap().ignore_versions = true;
    let probe = drive.probe_versions(false, &ctx).await.unwrap();
    assert!(!probe.historical_bytes && probe.current_unchanged);
    assert!(!drive.capabilities(64).native_history());
}

#[tokio::test]
async fn range_and_invalid_range_never_splice_versions() {
    let (drive, s, dir, _) = setup().await;
    let ctx = Context::default();
    let entry = ObjectRef {
        key: "object".into(),
        locator: "0".into(),
    };
    s.lock()
        .unwrap()
        .files
        .push((entry.key.clone(), vec![b"hello".to_vec()]));
    let to = dir.path().join("downloaded");
    for bad in [false, true] {
        s.lock().unwrap().bad_range = bad;
        std::fs::write(
            drive.state_path("download", "0:None:object"),
            if bad { b"xx" } else { b"he" },
        )
        .unwrap();
        drive.download(&entry, &to, 5, &ctx).await.unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"hello");
    }
    assert_eq!(s.lock().unwrap().ranges, ["bytes=2-", "bytes=2-"]);
}

#[tokio::test]
async fn two_independent_workspaces_rebuild_and_restore_versions_via_drive_http() {
    use crate::{Catalog, Change, Mutation, Protection, SpaceKey, VersionedStore};
    use std::fs;
    let (mut drive, server, dir, credentials) = setup().await;
    Arc::get_mut(&mut drive).unwrap().small_limit = SMALL_LIMIT;
    let ctx = Context::default();
    for protection in [Protection::Encrypted, Protection::Original] {
        let key = SpaceKey::generate().unwrap();
        let code = key.recovery_code();
        let namespace = key.namespace();
        let first = ObjectStore::bind(
            drive.clone(),
            namespace,
            &dir.path().join("first"),
            Access::Append,
        )
        .await
        .unwrap();
        let second = ObjectStore::bind(
            drive.clone(),
            namespace,
            &dir.path().join("second"),
            Access::Append,
        )
        .await
        .unwrap();
        let a = VersionedStore::create(first, key, protection, Uuid::new_v4(), &ctx)
            .await
            .unwrap();
        let path = dir.path().join("source");
        let payload = b"\xef\xbb\xbfhello\0world";
        fs::write(&path, payload).unwrap();
        let name = "项目/预算.txt";
        let first = a
            .stage(
                &Catalog::default(),
                Mutation::create(name.into()),
                Some(&path),
                &ctx,
            )
            .await
            .unwrap();
        server.lock().unwrap().lose_ack = true;
        a.publish(first.id, &ctx).await.unwrap();
        let object = first.object_id;
        let b = VersionedStore::open(
            second,
            SpaceKey::parse(&code).unwrap(),
            Uuid::new_v4(),
            &ctx,
        )
        .await
        .unwrap();
        let base = b.catalog(&ctx).await.unwrap();
        assert_eq!(base.current(object).unwrap().path, name);
        let mutate = |parent: Uuid, change: Change| Mutation {
            object,
            operation: Uuid::new_v4(),
            parents: vec![parent],
            path: name.into(),
            change,
        };
        fs::write(&path, b"local draft").unwrap();
        let draft = a
            .stage(&base, mutate(first.id, Change::Save), Some(&path), &ctx)
            .await
            .unwrap();
        fs::write(&path, b"remote version").unwrap();
        let next = b
            .stage(&base, mutate(first.id, Change::Save), Some(&path), &ctx)
            .await
            .unwrap();
        b.publish(next.id, &ctx).await.unwrap();
        assert!(matches!(a.publish(draft.id, &ctx).await, Err(Error::Stale)));
        let frozen = dir.path().join(draft.id.to_string());
        a.export_pending(draft.id, &frozen, &ctx).await.unwrap();
        assert_eq!(fs::read(&frozen).unwrap(), b"local draft");
        assert_eq!(a.pending().unwrap().len(), 1);
        a.discard(draft.id).unwrap();

        let base = a.catalog(&ctx).await.unwrap();
        let restore = a
            .stage(
                &base,
                mutate(next.id, Change::Restore { from: first.id }),
                None,
                &ctx,
            )
            .await
            .unwrap();
        a.publish(restore.id, &ctx).await.unwrap();
        let third = ObjectStore::bind(
            drive.clone(),
            namespace,
            &dir.path().join("third"),
            Access::Read,
        )
        .await
        .unwrap();
        let c = VersionedStore::open(third, SpaceKey::parse(&code).unwrap(), Uuid::new_v4(), &ctx)
            .await
            .unwrap();
        let index = c.catalog(&ctx).await.unwrap();
        assert_eq!(index.history(object, 0, 10).len(), 3);
        let restored = index.current(object).unwrap();
        assert_eq!(restored.parents, vec![next.id]);
        let copy = dir.path().join(restored.id.to_string());
        c.export(restored, &copy, &ctx).await.unwrap();
        assert_eq!(fs::read(copy).unwrap(), payload);
        // A broken disposable cache can be reconstructed from Drive.
        for entry in fs::read_dir(
            dir.path()
                .join("third")
                .join(namespace.simple().to_string()),
        )
        .unwrap()
        {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|ext| ext == "sealed") {
                fs::write(path, b"corrupt").unwrap();
            }
        }
        assert_eq!(
            c.catalog(&ctx).await.unwrap().heads(object),
            vec![restored.id]
        );
        let state = server.lock().unwrap();
        let prefix = format!("t1-{}-", namespace.simple());
        let records = state
            .files
            .iter()
            .filter(|(name, _)| name.starts_with(&prefix))
            .collect::<Vec<_>>();
        assert_eq!(records.len(), 6); // one descriptor, two payloads, three commits
        assert_eq!(
            records.iter().any(|(k, _)| k.contains("预算")),
            protection == Protection::Original
        );
        assert_eq!(
            records.iter().any(|(_, v)| v[0] == payload),
            protection == Protection::Original
        );
    }
    assert_eq!(credentials.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn browse_personal_drive_filter_files_and_create_only_an_explicit_unique_folder() {
    let count = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route("/files", get(|Query(q): Query<Params>| async move {
            assert_eq!(q["folder_token"], "");
            if q["page_token"].is_empty() {
                ok(json!({"files":[{"type":"file","name":"ignored","token":"blob"}],
                    "has_more":true,"page_token":"next"}))
            } else {
                assert_eq!(q["page_token"], "next");
                ok(json!({"files":[{"type":"folder","name":"existing","token":"dir"}],"has_more":false}))
            }
        }))
        .route("/files/create_folder", post(|State(writes): State<Arc<AtomicUsize>>, axum::Json(body): Json| async move {
            assert_eq!(body, json!({"name":"new","folder_token":""}));
            writes.fetch_add(1, Ordering::SeqCst);
            ok(json!({"token":"created"}))
        }))
        .with_state(count.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (mut drive, _, _dir, _) = setup().await;
    let client = Arc::get_mut(&mut drive).unwrap();
    client.root.clear();
    client.base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let ctx = Context::default();
    let folders = drive.folders(&ctx).await.unwrap();
    assert_eq!(folders.len(), 1);
    assert_eq!(folders[0].token, "dir");
    assert!(matches!(
        drive.list("", None, &ctx).await,
        Err(Error::Permission)
    ));
    assert!(matches!(
        drive.create_folder("existing", &ctx).await,
        Err(Error::NameConflict)
    ));
    assert!(matches!(
        drive.create_folder("../invalid", &ctx).await,
        Err(Error::Invalid)
    ));
    assert_eq!(count.load(Ordering::SeqCst), 0);
    assert_eq!(
        drive.create_folder("new", &ctx).await.unwrap().token,
        "created"
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn rate_limits_are_cancellable_and_permission_and_quota_failures_do_not_retry() {
    let calls = Arc::new(AtomicUsize::new(0));
    let app = Router::new()
        .route(
            "/files",
            get(|State(count): State<Arc<AtomicUsize>>| async move {
                let status = match count.fetch_add(1, Ordering::SeqCst) {
                    0 => StatusCode::FORBIDDEN,
                    1 => StatusCode::INSUFFICIENT_STORAGE,
                    _ => StatusCode::TOO_MANY_REQUESTS,
                };
                (
                    status,
                    [("retry-after", "120")],
                    axum::Json(json!({"code":1})),
                )
            }),
        )
        .with_state(calls.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (mut drive, _, _dir, _) = setup().await;
    Arc::get_mut(&mut drive).unwrap().base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    for error in [Error::Permission, Error::Quota] {
        assert_eq!(drive.folders(&Context::default()).await.err(), Some(error));
    }
    let cancel = tokio_util::sync::CancellationToken::new();
    let floor = Arc::new(AtomicUsize::new(0));
    let observed = floor.clone();
    let ctx = Context::new(cancel.clone(), move |phase, _, _| {
        if phase == "retrying" {
            cancel.cancel();
        }
    })
    .with_activity(move |event| {
        if let crate::Activity::Throttled(wait) = event {
            observed.store(wait.as_secs() as usize, Ordering::SeqCst);
        }
    });
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), drive.folders(&ctx))
        .await
        .unwrap();
    assert_eq!(result.err(), Some(Error::Cancelled));
    assert_eq!(floor.load(Ordering::SeqCst), 120);
    assert_eq!(calls.load(Ordering::SeqCst), 3);
    // The worker must not monopolize the profile for a 120-second sleep.
    let worker = Context::default().with_retry_wait_limit(std::time::Duration::from_secs(2));
    let result = tokio::time::timeout(std::time::Duration::from_secs(2), drive.folders(&worker))
        .await
        .unwrap();
    assert_eq!(result.err(), Some(Error::RateLimited));
    assert_eq!(calls.load(Ordering::SeqCst), 4);
}
mod restart;
