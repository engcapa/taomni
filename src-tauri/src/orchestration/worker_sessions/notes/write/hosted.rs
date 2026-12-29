//! Linux hosted-only. Exercise the ordinary editor, independent public
//! reader, WAL, another writer and restart on one disposable real profile.
use super::*;
use crate::orchestration::worker_sessions::Scope;

#[tokio::test]
#[ignore = "requires an isolated hosted Linux Core profile"]
async fn orchestration_native_notes_owner_preserves_independent_edits_and_archives_only_the_original_receipt()
 {
    let mut f = setup();
    f.editor.execute_batch("PRAGMA journal_mode=WAL").unwrap();
    let second = Connection::open(f.dir.join("notes.db")).unwrap();
    db::init_db(&second).unwrap();
    let stage = f.review();
    db::save_content(
        &second,
        &f.original,
        "Editor",
        "Other window",
        "Existing",
        "Another draft",
    )
    .unwrap();
    assert!(f.call(apply(&stage)).is_err());
    assert_eq!(f.count(), 1);
    assert_eq!(f.item(&f.original).body, "Other window");
    let owned = f.create();
    let reader = Connection::open(f.dir.join("notes.db")).unwrap();
    assert_eq!(
        source::select(&reader, Scope::NoteRead, NAME, f.entry.vault_epoch())
            .unwrap()
            .output(),
        json!({"title":NAME,"body":BODY})
    );
    let stale = f.archive(&owned);
    f.entry.on_vault_locked(now_ms()).unwrap();
    f.entry.on_vault_unlocked();
    assert!(f.call(apply(&stale)).is_err());
    let undo = f.archive(&owned);
    db::save_content(&second, id(&owned), NAME, "Edited", NAME, BODY).unwrap();
    db::save_content(&second, id(&owned), NAME, BODY, NAME, "Edited").unwrap();
    assert!(f.call(apply(&undo)).is_err());
    f.restart();
    assert_eq!(f.first(&owned)["state"], "changed");
    assert!(f.call(check(&owned)).is_err());
    let next = "Independent copy";
    let view = f.call(draft(next)).unwrap();
    // Drop the reply. No retry and no query of a different source.
    let action = apply(&view);
    drop(f.call(action.clone()).unwrap());
    f.restart();
    assert!(f.call(action).is_err());
    assert_eq!(f.first(&view)["state"], "created");
    let preview = f.archive(&view);
    let receipt = f.call(apply(&preview)).unwrap();
    f.restart();
    assert_eq!(f.first(&receipt)["state"], "archived");
    assert!(source::select(&reader, Scope::NoteRead, next, f.entry.vault_epoch()).is_err());
    assert_eq!(
        db::get_note(&second, id(&receipt)).unwrap().unwrap().body,
        BODY
    );
    assert!(
        db::get_note(&second, id(&receipt))
            .unwrap()
            .unwrap()
            .archived_at
            .is_some()
    );
    assert!(f.item(id(&owned)).archived_at.is_none());
    assert_eq!(f.item(&f.original).title, "Editor");
    assert_eq!(f.count(), 3);
}
