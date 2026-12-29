//! Exercise the complete session schema and WAL on a disposable hosted
//! desktop. The test never opens a Browser or a network connection.
use super::*;

#[tokio::test]
#[ignore = "Requires an isolated hosted Linux or macOS desktop profile"]
async fn orchestration_native_development_browser_profile_matches_the_library_after_restart() {
    let mut f = setup();
    db::init_db(&f.core).unwrap();
    f.core.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    let other = Connection::open(f.root.join("taomni.db")).unwrap();
    let first = f.save("QA preview");
    let old = db::list_sessions(&other, None).unwrap().remove(0);
    assert!(old.last_connected_at.is_none());
    assert_eq!(old.host, "http://127.0.0.1:5173/");
    let pending = f.call(duplicate(&first, "Second")).unwrap();
    let mut edited = old.clone();
    edited.name = "New local name".into();
    db::save_session(&other, &edited).unwrap();
    db::save_session(&other, &old).unwrap();
    assert!(f.call(apply(&pending)).is_err());
    let preview = f.call(duplicate(&first, "Second")).unwrap();
    let saved = f.call(apply(&preview)).unwrap();
    assert_eq!(
        saved["profile"]["originalOperationId"],
        first["operationId"]
    );
    assert_eq!(db::list_sessions(&other, None).unwrap().len(), 2);
    drop(other);
    f.restart();
    assert_eq!(f.get(&first).unwrap()["profile"], first);
    db::delete_session(&f.core, &old.id).unwrap();
    assert!(f.get(&first).is_err());
    let second = f.get(&saved["profile"]).unwrap();
    assert_eq!(second["profile"], saved["profile"]);
    assert_eq!(
        db::list_sessions(&f.core, None).unwrap()[0].name,
        "Dev · Second"
    );
    assert_eq!(f.count(), 1);
}
