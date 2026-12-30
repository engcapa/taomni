//! Real Core requests over isolated synthetic bytes and SQLite. No Git,
//! live profile or native platform commands are used by these unit tests.
use super::*;
use flate2::{Compression, write::ZlibEncoder};
use std::os::unix::fs::MetadataExt;

const NOTE: &str = "report.public.txt";
const TEXT: &str = "Reviewed public result\nThe staged version.";
const RECEIPT: &str = "artifact.retire.v1.staged-copy.wt-d-1";
const POLICY: &str = "worktree.staged.private.v1";

pub(super) fn oid(data: &[u8]) -> [u8; 20] {
    let mut hash = Sha1::new();
    hash.update(format!("blob {}\0", data.len()));
    hash.update(data);
    hash.finalize().into()
}
fn zlib(raw: &[u8]) -> Vec<u8> {
    let mut zip = ZlibEncoder::new(Vec::new(), Compression::fast());
    zip.write_all(raw).unwrap();
    zip.finish().unwrap()
}
pub(super) fn wrap(bytes: &[u8]) -> Vec<u8> {
    let mut data = format!("blob {}\0", bytes.len()).into_bytes();
    data.extend_from_slice(bytes);
    zlib(&data)
}
fn tree_oid(disk: Option<&[u8]>) -> String {
    let mut entries = b"100644 guide.txt\0".to_vec();
    entries.extend_from_slice(&oid(b"original"));
    if let Some(body) = disk {
        entries.extend_from_slice(format!("100644 {NOTE}\0").as_bytes());
        entries.extend_from_slice(&oid(body));
    }
    let mut digest = Sha1::new();
    digest.update(format!("tree {}\0", entries.len()));
    digest.update(entries);
    hex::encode(digest.finalize())
}

fn encoded(format: u8, name: &str, bytes: &[u8], change: &str) -> Vec<u8> {
    let mut output = b"DIRC\0\0\0\0\0\0\0\0".to_vec();
    output[7] = format;
    let mut previous = 0;
    let mut add = |path: &str, body: &[u8], extended: u16, executable: bool| {
        output[11] += 1;
        let entry = index_bytes(body, executable);
        output.extend_from_slice(&entry[12..72]);
        let flags = (path.len() as u16) | if extended == 0 { 0 } else { 0x4000 };
        output.extend_from_slice(&flags.to_be_bytes());
        if extended != 0 {
            output.extend_from_slice(&extended.to_be_bytes());
        }
        if format == 4 {
            output.push(previous);
        }
        output.extend_from_slice(path.as_bytes());
        output.push(0);
        if format != 4 {
            while !(output.len() - 12).is_multiple_of(8) {
                output.push(0);
            }
        }
        previous = path.len() as u8;
    };
    add(
        "guide.txt",
        b"original",
        if format == 3 { 0x4000 } else { 0 },
        false,
    );
    let flags = match change {
        "skip" => 0x4000,
        "intent" => 0x2000,
        _ => 0,
    };
    add(
        name,
        if change == "intent" { b"" } else { bytes },
        flags,
        change == "executable",
    );
    if change == "duplicate" {
        add("second.public.txt", bytes, 0, false);
    }
    let sum = Sha1::digest(&output);
    output.extend_from_slice(&sum);
    output
}

fn profile(f: &Fixture) -> PathBuf {
    f._temp.path().canonicalize().unwrap().join("profile")
}
pub(super) fn destination(f: &Fixture, v: &Value) -> PathBuf {
    let op = v["operationId"].as_str().unwrap();
    assert!(valid_token(op));
    profile(f)
        .join(format!("recovered-stage-{op}"))
        .join("public.txt")
}
pub(super) fn object_path(f: &Fixture, bytes: &[u8]) -> PathBuf {
    let id = hex::encode(oid(bytes));
    f.origin
        .repo
        .common
        .join("objects")
        .join(&id[..2])
        .join(&id[2..])
}
pub(super) fn private(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}
pub(super) fn create(path: &Path, body: &[u8], mode: u32) {
    let mut file = fs::OpenOptions::new()
        .mode(mode)
        .write(true)
        .create_new(true)
        .open(path)
        .unwrap();
    file.write_all(body).unwrap();
}
pub(super) fn build(
    format: u8,
    name: &str,
    bytes: &[u8],
    change: &str,
    disk: Option<&[u8]>,
    wire: &[u8],
) -> Fixture {
    let f = original();
    let base = f._temp.path().canonicalize().unwrap();
    private_root(&base, &f.origin.repo.common);
    fs::remove_file(path(&f).with_file_name("locked")).unwrap();
    private(&f.origin.checkout, 0o700);
    private(&f.origin.checkout.join("guide.txt"), 0o600);
    let expected = tree_oid(disk);
    if let Some(content) = disk {
        create(&f.origin.checkout.join(NOTE), content, 0o600);
        fs::write(
            f.origin.repo.common.join(REFERENCE),
            format!("{expected}\n"),
        )
        .unwrap();
        f.owner
            .commit(|s| {
                s.conn
                    .execute(
                        "UPDATE worktree_artifacts SET tree_oid=?1 WHERE worktree_id=?2",
                        params![expected, ID],
                    )
                    .unwrap();
                let row = Entry::retained(s, ID)?;
                write(s, &row.owned_key(), &row.seal(s, &f.origin.repo)?, 4)
            })
            .unwrap();
    } else {
        assert_eq!(expected, TREE);
    }
    put(&f, &encoded(format, name, bytes, change));
    let object = object_path(&f, bytes);
    let fanout = object.parent().unwrap();
    fs::create_dir_all(fanout).unwrap();
    private(fanout, 0o700);
    private(fanout.parent().unwrap(), 0o700);
    create(&object, wire, 0o400);
    f
}
pub(super) fn boundary(f: &Fixture, after: bool) -> (IndexWitness, Option<String>) {
    let tree = f
        .owner
        .with_store(|s| Ok::<_, String>(Entry::retained(s, ID).unwrap().tree))
        .unwrap();
    IndexWitness::capture_for(
        &f.origin.repo.root,
        &f.origin.checkout,
        BRANCH,
        &mut || true,
        after.then_some((REFERENCE, tree.as_str())),
    )
    .unwrap()
}
fn bind(f: &mut Fixture, mut initial: IndexWitness) {
    let (next, publication) = boundary(f, true);
    assert!(initial.pair(&next, publication));
    f.owner
        .commit(|s| ledger::publish(s, &Entry::retained(s, ID)?, &initial))
        .unwrap();
    held(f);
}
fn publish(mut f: Fixture) -> Fixture {
    let (before, _) = boundary(&f, false);
    bind(&mut f, before);
    f
}
pub(super) fn source(format: u8, disk: Option<&[u8]>) -> Fixture {
    let bytes = TEXT.as_bytes();
    publish(build(format, NOTE, bytes, "", disk, &wrap(bytes)))
}
fn account(f: &Fixture) -> String {
    f.owner.subscribe("main").unwrap().subscription_id
}
fn command(sub: &str, action: Value) -> Value {
    json!({"type":"stageRecovery","subscriptionId":sub,"action":action})
}
pub(super) fn send(f: &Fixture, sub: &str, action: Value) -> Result<Value> {
    f.call("main", command(sub, action))
}
fn inspect_copy(f: &Fixture, sub: &str) -> Value {
    send(f, sub, json!({"type":"inspect","worktreeId":ID})).unwrap()
}
pub(super) fn read_copy(offer: &Value) -> Value {
    json!({"type":"review","worktreeId":ID,"review":offer["review"],"position":offer["position"],"confirmed":true})
}
pub(super) fn save_copy(view: &Value) -> Value {
    json!({"type":"save","worktreeId":ID,"operationId":view["operationId"],"review":view["review"],
           "position":view["position"],"confirmed":true,"acknowledgePublic":true,"acknowledgePrivateCopy":true})
}
fn preview(f: &Fixture, sub: &str) -> Value {
    let offer = inspect_copy(f, sub);
    assert_eq!(offer["status"], "scope", "{offer}");
    assert!(offer["stored"].is_null());
    assert!(offer.get("text").is_none());
    let view = send(f, sub, read_copy(&offer)).unwrap();
    assert_eq!(view["status"], "preview");
    assert_eq!(view["inspection"], offer["review"]);
    assert_ne!(view["review"], offer["review"]);
    assert_eq!(view["expiresAtMs"], offer["expiresAtMs"]);
    assert_eq!(view["position"], offer["position"]);
    assert_eq!(view["format"], offer["format"]);
    assert_eq!(view["quarantined"], true);
    assert!(!destination(f, &view).exists());
    view
}
fn record(f: &Fixture) -> Option<Value> {
    read(&f.owner.store_guard().unwrap(), RECEIPT).unwrap()
}
pub(super) fn reopen(mut f: Fixture) -> Fixture {
    let home = profile(&f);
    drop(f.owner);
    f.owner = OrchestrationService::open_persistent(&home, "g").unwrap();
    f
}

#[test]
fn r846_all_original_index_formats_require_separate_consent_and_reopen_only_the_verified_private_copy()
 {
    for version in [2, 3, 4] {
        for present in [false, true] {
            let disk = present.then_some(&b"untouched current text"[..]);
            let f = source(version, disk);
            let before = f.state();
            let sub = account(&f);
            let index = fs::read(path(&f)).unwrap();
            let object = fs::read(object_path(&f, TEXT.as_bytes())).unwrap();
            let view = preview(&f, &sub);
            assert_eq!(view["position"], 2);
            assert_eq!(view["format"], version);
            assert_eq!(view["onlyStaged"], !present);
            assert_eq!(view["text"], TEXT);
            assert_eq!(view["bytes"], TEXT.len());
            let approval = save_copy(&view);
            let receipt = send(&f, &sub, approval.clone()).unwrap();
            assert!(send(&f, &sub, approval.clone()).is_err());
            assert_eq!(receipt["status"], "saved");
            assert_eq!(receipt["sourceChanged"], false);
            assert_eq!(receipt["operationId"], view["operationId"]);
            assert!(receipt.get("text").is_none());
            let output = destination(&f, &view);
            assert_eq!(fs::read_to_string(&output).unwrap(), TEXT);
            assert_eq!(output.metadata().unwrap().mode() & 0o7777, 0o600);
            assert_eq!(
                output.parent().unwrap().metadata().unwrap().mode() & 0o7777,
                0o700
            );
            let id = output.metadata().unwrap().ino();
            let proof = record(&f);
            let f = reopen(f);
            let again = account(&f);
            assert!(send(&f, &again, approval).is_err());
            let scope = inspect_copy(&f, &again);
            assert_eq!(scope["stored"], view["operationId"]);
            let opened = send(&f, &again, read_copy(&scope)).unwrap();
            assert_eq!(opened["status"], "opened");
            assert_eq!(opened["text"], TEXT);
            assert_eq!(opened["storedAtMs"], receipt["storedAtMs"]);
            assert!(opened["review"].is_null());
            assert_eq!(output.metadata().unwrap().ino(), id);
            assert_eq!(proof, record(&f));
            assert_eq!(f.state(), before);
            assert_eq!(fs::read(path(&f)).unwrap(), index);
            assert_eq!(fs::read(object_path(&f, TEXT.as_bytes())).unwrap(), object);
            assert_eq!(fs::read(f.origin.checkout.join(NOTE)).ok().as_deref(), disk);
            assert!(f.item().is_err());
            active(&f);
        }
    }
}

#[test]
fn r846_legacy_index_receipts_and_unpaired_object_captures_never_acquire_recovery_permission() {
    let b = TEXT.as_bytes();
    for mode in ["legacy", "missing", "changed", "lost"] {
        let mut f = build(2, NOTE, b, "", None, &wrap(b));
        if mode == "legacy" {
            remember_index(&f);
            held(&mut f);
        } else if mode == "missing" {
            held(&mut f);
        } else {
            let (before, _) = boundary(&f, false);
            let original = object_path(&f, b);
            fs::rename(&original, original.with_extension("other")).unwrap();
            if mode == "changed" {
                create(&original, &wrap(b), 0o400);
            }
            bind(&mut f, before);
        }
        assert_eq!(inspect_copy(&f, &account(&f))["status"], "unavailable");
        let report = evaluate(&f);
        assert_eq!(
            report["staging"]["original"],
            if mode == "missing" {
                "unavailable"
            } else {
                "exact"
            }
        );
        assert!(record(&f).is_none());
    }
}

#[test]
fn r846_public_name_regular_mode_and_single_unambiguous_slot_are_mandatory() {
    let bytes = TEXT.as_bytes();
    for (name, change) in [
        ("report.txt", ""),
        ("password.public.txt", ""),
        ("private.public.txt", ""),
        ("report.PUBLIC.txt", ""),
        ("notes/report.public.txt", ""),
        (NOTE, "executable"),
        (NOTE, "skip"),
        (NOTE, "intent"),
        (NOTE, "duplicate"),
    ] {
        let f = publish(build(3, name, bytes, change, None, &wrap(bytes)));
        assert_eq!(
            inspect_copy(&f, &account(&f))["status"],
            "unavailable",
            "{name} {change}"
        );
        assert!(record(&f).is_none());
    }
    let f = source(4, Some(bytes));
    let user = account(&f);
    let source = inspect_copy(&f, &user);
    assert!(send(&f, &user, read_copy(&source)).is_err());
    assert!(record(&f).is_none());
}

#[test]
fn r846_only_the_canonical_checked_loose_blob_can_reach_the_text_review() {
    let body = TEXT.as_bytes();
    let mut trailing = wrap(body);
    trailing.push(0);
    let mut truncated = wrap(body);
    truncated.pop();
    let mut second = wrap(body);
    second.extend_from_slice(&wrap(body));
    for wire in [
        trailing,
        truncated,
        second,
        b"uncompressed".to_vec(),
        zlib(b"blob 03\0abc"),
        zlib(b"blob 1\0longer"),
        zlib(b"tree 0\0"),
        wrap(b"another object"),
        wrap(&vec![b'x'; 131072]),
    ] {
        let f = publish(build(2, NOTE, body, "", None, &wire));
        let sub = account(&f);
        let offer = inspect_copy(&f, &sub);
        assert_eq!(offer["status"], "scope");
        assert!(send(&f, &sub, read_copy(&offer)).is_err());
        assert!(record(&f).is_none());
    }
}

#[test]
fn r846_secrets_binary_formatting_and_expansion_limits_never_release_untrusted_text() {
    for bytes in [
        b"\xff\xfe".as_slice(),
        b" ",
        b"\0hidden",
        b"../private",
        b"README.public.txt",
        b"https://example.invalid",
        b"<cmd>",
        b"authorization",
        b"\x1b[31mdata",
        b"x\r\ny",
        b"a\tb",
        b"api_key=hidden",
        &vec![b'x'; 8193],
    ] {
        let f = publish(build(4, NOTE, bytes, "", None, &wrap(bytes)));
        let sub = account(&f);
        let offer = inspect_copy(&f, &sub);
        assert_eq!(offer["status"], "scope");
        assert!(send(&f, &sub, read_copy(&offer)).is_err());
        assert!(record(&f).is_none());
    }
    let text = "文 ".repeat(2047) + "文a";
    assert_eq!(text.len(), 8192);
    let f = publish(build(
        3,
        NOTE,
        text.as_bytes(),
        "",
        None,
        &wrap(text.as_bytes()),
    ));
    let sub = account(&f);
    let view = preview(&f, &sub);
    assert_eq!(view["text"], text);
    let out = send(&f, &sub, save_copy(&view)).unwrap();
    assert_eq!(fs::read_to_string(destination(&f, &out)).unwrap(), text);
}

#[path = "recovery_edges.rs"]
mod edges;
#[cfg(target_os = "linux")]
#[path = "recovery_hosted.rs"]
mod hosted;

#[path = "recovery_reconcile_tests.rs"]
pub(super) mod interrupted;
