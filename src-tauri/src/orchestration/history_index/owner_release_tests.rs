//! Original-run results must still describe the underlying metadata.
//! Only the identifier policy for legacy sessions differs from comparison.
use super::*;

fn rejected(s: &mut OrchestrationStore, own: &str, selected: &[Value]) {
    let error = search(s, own, selected, "audit").unwrap_err();
    assert_eq!(error.message_key, "orch.error.historyIndexChanged");
    assert!(error.details.is_none());
}

#[test]
fn r1881_wrong_run_in_the_last_source_withholds_the_whole_response() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let own = run(&mut s, "desktop-human", "audit");
    let other = run(&mut s, "desktop-human", "peer");
    let first = task(&mut s, &own, "audit");
    let foreign = task(&mut s, &other, "audit");
    let objective = binding(&begin(&mut s, &own, "objective"));
    let tasks = binding(&begin(&mut s, &own, "tasks"));
    let both = [objective.clone(), tasks];
    assert_eq!(
        search(&mut s, &own, &both, "audit").unwrap()[1]["entities"],
        json!([first])
    );
    assert_eq!(
        s.conn
            .execute(
                "UPDATE history_documents SET entity=?1 WHERE entity=?2",
                params![foreign, first]
            )
            .unwrap(),
        1
    );
    rejected(&mut s, &own, &both);
    assert_eq!(
        search(&mut s, &own, &[objective], "audit").unwrap()[0]["entities"],
        json!([own])
    );
    // Rebuilding is an explicit recovery. The invalid binding never retargets itself.
    apply(
        &mut s,
        &own,
        json!({"type":"start","source":"tasks","confirmed":true,"previous":both[1]}),
    )
    .unwrap();
    rejected(&mut s, &own, &both);
    let rebuilt = Index::load(&s, &own, Source::Tasks)
        .unwrap()
        .unwrap()
        .status();
    assert_eq!(
        search(&mut s, &own, &[binding(&rebuilt)], "audit").unwrap()[0]["entities"],
        json!([first])
    );
}

#[test]
fn r1882_visible_and_hidden_postings_must_still_match_the_source() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let own = run(&mut s, "desktop-human", "owner");
    for i in 0..21 {
        task(&mut s, &own, &format!("audit item {i}"));
    }
    let selection = [binding(&begin(&mut s, &own, "tasks"))];
    let hits = search(&mut s, &own, &selection, "audit").unwrap();
    assert_eq!(hits[0]["entities"].as_array().unwrap().len(), 20);
    assert_eq!(hits[0]["more"], true);
    for offset in [0, 20] {
        let id: i64 = s
            .conn
            .query_row(
                "SELECT id FROM history_documents ORDER BY id DESC LIMIT 1 OFFSET ?1",
                [offset],
                |r| r.get(0),
            )
            .unwrap();
        let words: String = s
            .conn
            .query_row(
                "SELECT terms FROM history_postings WHERE rowid=?1",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            s.conn
                .execute(
                    "UPDATE history_postings SET terms=terms||' modified' WHERE rowid=?1",
                    [id]
                )
                .unwrap(),
            1
        );
        rejected(&mut s, &own, &selection);
        s.conn
            .execute(
                "UPDATE history_postings SET terms=?1 WHERE rowid=?2",
                params![words, id],
            )
            .unwrap();
        assert_eq!(search(&mut s, &own, &selection, "audit").unwrap(), hits);
    }
}

#[test]
fn r1883_another_event_in_the_run_cannot_stand_in_for_the_matched_event() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let own = run(&mut s, "desktop-human", "owner");
    let first = s
        .append_event(Some(&own), &own, 1, "audit.ready", &json!({}), 102)
        .unwrap();
    let second = s
        .append_event(Some(&own), &own, 1, "other.ready", &json!({}), 103)
        .unwrap();
    let selection = [binding(&begin(&mut s, &own, "events"))];
    assert_eq!(
        search(&mut s, &own, &selection, "audit").unwrap()[0]["entities"],
        json!([first.to_string()])
    );
    // The replacement belongs to this run and has a valid event ID, but
    // the indexed terms were produced by a different event.
    assert_eq!(
        s.conn
            .execute(
                "UPDATE history_documents SET entity='temporary' WHERE entity=?1",
                [second.to_string()]
            )
            .unwrap(),
        1
    );
    assert_eq!(
        s.conn
            .execute(
                "UPDATE history_documents SET entity=?1 WHERE entity=?2",
                params![second.to_string(), first.to_string()]
            )
            .unwrap(),
        1
    );
    rejected(&mut s, &own, &selection);
}

#[test]
fn r1884_a_legacy_session_stays_local_and_cannot_be_relabelled() {
    let mut s = OrchestrationStore::open_in_memory("g").unwrap();
    let own = run(&mut s, "desktop-human", "owner");
    task(&mut s, &own, "ready");
    let dispatch = s.claim_next(102).unwrap().unwrap();
    s.conn.execute("INSERT INTO sessions(id,dispatch_id,provider,version,profile_ref,native_session_ref,workspace_identity,updated_at)
            VALUES('local-session',?1,'audit','release','profile','private','workspace',103)",[&dispatch.dispatch_id]).unwrap();
    let selection = [binding(&begin(&mut s, &own, "sessions"))];
    assert_eq!(
        search(&mut s, &own, &selection, "audit").unwrap()[0]["entities"],
        json!(["local-session"])
    );
    let row = Index::load(&s, &own, Source::Sessions).unwrap().unwrap();
    assert!(
        row.verified_query(&s, &own, "audit", &EphemeralSecretFilter::new(1, vec![]))
            .is_err()
    );
    assert_eq!(
        s.conn
            .execute(
                "UPDATE history_documents SET entity='replacement' WHERE entity='local-session'",
                []
            )
            .unwrap(),
        1
    );
    rejected(&mut s, &own, &selection);
}
