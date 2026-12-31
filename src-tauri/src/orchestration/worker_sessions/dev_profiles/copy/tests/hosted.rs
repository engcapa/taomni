use super::*;

#[tokio::test]
#[ignore = "Hosted isolated Unix schema, WAL, identity replacement and restart"]
async fn orchestration_native_explicit_library_copy_uses_original_wal_and_cannot_recover_old_authority()
 {
    let mut f = library();
    db::init_db(&f.core).unwrap();
    f.core.execute_batch("PRAGMA journal_mode=WAL;").unwrap();
    let concurrent = Connection::open(f.root.join("taomni.db")).unwrap();
    let old = f.proposal();
    db::update_last_connected(&concurrent, ID, CREATED + 3).unwrap();
    db::save_session(&concurrent, &editor()).unwrap();
    assert!(f.copy(save(&old)).is_err());
    let pending = f.proposal();
    f.copy(save(&pending)).unwrap();
    assert_eq!(f.copy(read_back(&pending)).unwrap()["status"], "matched");
    let id = pending["receipt"]["copyId"].as_str().unwrap();
    let copy = db::get_session(&concurrent, id).unwrap();
    assert_eq!(copy.name, "Dev · Preview");
    assert!(copy.last_connected_at.is_none());
    assert_eq!(copy.auth_method.as_str(), "None");
    assert_eq!(copy.options_json, r#"{"disableAiWrite":true}"#);
    drop(concurrent);
    let mut selection = inspect();
    selection["label"] = json!("Second");
    let source = f.copy(selection).unwrap();
    let review = f.copy(approve(&source)).unwrap();
    f.restart();
    assert_eq!(f.count(), 2);
    assert!(f.copy(save(&review)).is_err());
    assert!(f.copy(read_back(&pending)).is_err());
    assert_eq!(f.list()["items"], json!([]));
    assert_eq!(
        json!(db::get_session(&f.core, ID).unwrap()),
        json!(editor())
    );

    let mut other = inspect();
    other["label"] = json!("Other");
    let first = f.copy(other).unwrap();
    let proposal = f.copy(approve(&first)).unwrap();
    let path = f.root.join("taomni.db");
    let original = f.root.join("source.db");
    fs::rename(&path, &original).unwrap();
    fs::copy(&original, &path).unwrap();
    assert!(f.copy(save(&proposal)).is_err());
    assert!(f.copy(inspect()).is_err());
    assert_eq!(f.count(), 2);
    println!("library-copy wal=checked source=unchanged duplicate=denied restart=revoked grants=0");
}
