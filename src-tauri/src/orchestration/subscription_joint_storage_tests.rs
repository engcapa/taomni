//! Preserve the original v34 size limit and deny restored charter openings.
use super::*;

#[test]
fn r2871_two_and_six_seat_rollovers_export_neither_private_openings_nor_authority() {
    for size in [2, 6] {
        let f = partial(true, size);
        let d = &f.d;
        let approval = approve_replacement(&f, 100, true, 2);
        let returned = approval["consents"].as_array().unwrap().last().unwrap();
        let sensitive = returned["reference"].as_str().unwrap().to_owned();
        let receipt = renewal(d, approval).unwrap();
        let end = receipt["budget"]["resetAtMs"].as_i64().unwrap();
        let operation = receipt["operationId"].as_str().unwrap();
        let private = format!("budget.restricted.joint.v1.{operation}");
        let scope = d.scope.clone();
        let profile = d.owner.data_dir().unwrap().to_owned();
        let (encoded, body, master) = {
            let s = d.owner.store_guard().unwrap();
            let (funding,body,master):(String,String,String)=s.conn.query_row(
                "SELECT r.restricted_funding_json,p.value_json,a.result FROM budget_cycle_rollovers r
                  JOIN settings p ON p.key=?3 JOIN audit_log a ON a.operation_id=?4
                  WHERE r.scope_key=?1 AND r.next_reset_at_ms=?2",params![d.scope,end,private,operation],
                  |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
            (funding, body, master)
        };
        let stored: Value = serde_json::from_str(&encoded).unwrap();
        assert!(encoded.len() <= 8192);
        assert_eq!(stored["members"].as_array().unwrap().len(), size);
        assert!(stored.get("jointReplacement").is_none());
        assert!(body.contains(&sensitive));
        if size == 6 {
            assert!(
                encoded.len() + body.len() > 8192,
                "the old 8 KiB row must not absorb independent consent bodies"
            );
        }
        let attestation: Value = serde_json::from_str(&master).unwrap();
        assert_eq!(
            attestation["jointReplacement"],
            hex::encode(Sha256::digest(body.as_bytes()))
        );
        for public in [
            &encoded,
            &master,
            &status(d).to_string(),
            &d.send("main", "settings.get", json!({}))
                .result
                .unwrap()
                .to_string(),
        ] {
            assert!(!public.contains(&sensitive));
            assert!(!public.contains("sourceReview"));
        }
        let folder = tempfile::tempdir().unwrap();
        let output = folder.path().canonicalize().unwrap().join("backup");
        Directory::create(&output).unwrap();
        let file = output.join("redacted.db");
        let s = d.owner.store_guard().unwrap();
        // Unrelated setting and all factual grant/consent audit records survive.
        s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES('budget.restricted.other.v1.keep','true',1)",[]).unwrap();
        s.backup_to_path(&file).unwrap();
        let backup = rusqlite::Connection::open(&file).unwrap();
        let assert_scrubbed = |c: &rusqlite::Connection| {
            assert_eq!(
                c.query_row(
                    "SELECT count(*) FROM settings WHERE key=?1",
                    [&private],
                    |r| r.get::<_, i64>(0)
                )
                .unwrap(),
                0
            );
            assert_eq!(
                c.query_row(
                    "SELECT value_json FROM settings WHERE key='budget.restricted.other.v1.keep'",
                    [],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
                "true"
            );
            assert_eq!(
                c.query_row(
                    "SELECT result FROM audit_log WHERE operation_id=?1",
                    [operation],
                    |r| r.get::<_, String>(0)
                )
                .unwrap(),
                master
            );
            assert_eq!(c.query_row("SELECT restricted_funding_json FROM budget_cycle_rollovers WHERE scope_key=?1 AND next_reset_at_ms=?2",params![scope,end],|r|r.get::<_,String>(0)).unwrap(),encoded);
        };
        assert_scrubbed(&backup);
        drop(backup);
        assert!(
            !std::fs::read(&file)
                .unwrap()
                .windows(sensitive.len())
                .any(|w| w == sensitive.as_bytes())
        );
        // Open the same-generation backup: removal of the proof is itself
        // terminal, without relying on the generation mismatch alone.
        let restored = OrchestrationStore::open_read_only(&file, "generation-a").unwrap();
        assert!(
            OriginalFunding::load(
                &restored,
                &d.scope,
                end,
                receipt["review"].as_str().unwrap(),
                size,
                end + 1
            )
            .is_err()
        );
        drop(s);
        // Force the existing generation transition, on the disposable fixture.
        // Reopen only after the original persistent owner is dropped.
        let Data {
            owner,
            _folder: keep_folder,
            ..
        } = f.d;
        drop(owner);
        let rotated = OrchestrationService::open_persistent(&profile, "generation-b").unwrap();
        assert_scrubbed(&rotated.store_guard().unwrap().conn);
        drop(rotated);
        drop(keep_folder);
    }
}
