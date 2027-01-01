use super::*;
use taomni_sync::{Approval, Packet};

fn device() -> Connection {
    let c = Connection::open_in_memory().unwrap();
    db::init_db(&c).unwrap();
    c
}
fn commit(conn: &mut Connection, key: &Key) -> Option<Packet> {
    let listed = execute(conn, key, Action::Status).unwrap().known;
    let preview = execute(
        conn,
        key,
        Action::Plan {
            listed: listed.clone(),
            approval: None,
        },
    )
    .unwrap()
    .review
    .unwrap();
    assert!(preview.conflicts.is_empty());
    let result = execute(
        conn,
        key,
        Action::Plan {
            listed,
            approval: Some(Approval {
                proof: preview.proof,
                ..Default::default()
            }),
        },
    )
    .unwrap();
    if let Some(p) = &result.pending {
        execute(conn, key, Action::Ack { op: p.op }).unwrap();
    }
    result.pending
}
#[test]
fn merge_existing_databases_keep_local_sources_steps_and_tag_ids() {
    let key = Key::parse(Kind::Notes, &Key::generate(Kind::Notes).unwrap()).unwrap();
    let mut a = device();
    let mut b = device();
    for (conn, id) in [(&a, "a"), (&b, "b")] {
        conn.execute("INSERT INTO note_tags VALUES(?,'work',NULL,1,1)", [id])
            .unwrap();
        conn.execute("INSERT INTO notes(id,title,body,source_uri,created_at,updated_at) VALUES(?,'first','body','local',2,2)",[id]).unwrap();
        conn.execute("INSERT INTO note_tag_links VALUES(?1,?1)", [id])
            .unwrap();
        conn.execute(
            "INSERT INTO note_steps VALUES(?1,?1,'step',NULL,0,2,2)",
            [id],
        )
        .unwrap();
    }
    let packet = commit(&mut a, &key).unwrap();
    execute(&mut b, &key, Action::Receive { packet }).unwrap();
    assert!(db::get_note(&b, "a").unwrap().is_none());
    let packet = commit(&mut b, &key).unwrap();
    let n = db::get_note(&b, "a").unwrap().unwrap();
    assert_eq!(n.tags[0].id, "b");
    assert_eq!(n.steps[0].title, "step");
    assert!(n.source_uri.is_none());
    b.execute("UPDATE notes SET title='renamed' WHERE id='a'", [])
        .unwrap();
    execute(&mut a, &key, Action::Receive { packet }).unwrap();
    assert!(commit(&mut a, &key).is_none());
    let packet = commit(&mut b, &key).unwrap();
    execute(&mut a, &key, Action::Receive { packet }).unwrap();
    assert!(commit(&mut a, &key).is_none());
    let n = db::get_note(&a, "a").unwrap().unwrap();
    assert_eq!(n.title, "renamed");
    assert_eq!(n.source_uri.as_deref(), Some("local"));
    db::delete_note(&a, "b").unwrap();
    let packet = commit(&mut a, &key).unwrap();
    execute(&mut b, &key, Action::Receive { packet }).unwrap();
    assert!(commit(&mut b, &key).is_none());
    assert!(db::get_note(&b, "b").unwrap().is_none());
}
