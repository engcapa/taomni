use super::*;
use crate::orchestration::contract::{ORCHESTRATION_PROTOCOL_V1, OrchestrationResponse};
use std::{fs, io::Write, path::PathBuf};

struct Fixture {
    service: OrchestrationService,
    actor: AuthenticatedPrincipal,
    profile: PathBuf,
    dir: PathBuf,
    log: PathBuf,
    _temp: tempfile::TempDir,
}

pub(super) fn line(n: usize) -> String {
    format!(
        "{}\n",
        json!({"sessionId":"meter","requestId":format!("req-{n}"),
        "message":{"id":format!("m-{n}"),"model":"claude-sonnet-4","usage":{"input_tokens":2,"output_tokens":1}},
        "content":"transcript text never saved in job state"})
    )
}

impl Fixture {
    fn new(count: usize) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let profile = temp.path().canonicalize().unwrap();
        let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
        let actor = AuthenticatedPrincipal::desktop_human("main", now_ms());
        let dir = profile.join("logs");
        fs::create_dir(&dir).unwrap();
        let log = dir.join("test.jsonl");
        fs::write(&log, (0..count).map(line).collect::<String>()).unwrap();
        Self {
            service,
            actor,
            profile,
            dir,
            log,
            _temp: temp,
        }
    }
    fn request(&self, id: &str, extra: Value) -> OrchestrationRequest {
        let mut params = json!({"directory":self.dir,"provider":"auto"});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            request_id: id.into(),
            command: COMMAND.into(),
            params,
        }
    }
    fn scan(&self, id: &str, extra: Value) -> OrchestrationResponse {
        self.service.execute(&self.actor, self.request(id, extra))
    }
    fn latest(&self) -> Value {
        let value = status(&self.service, &self.actor, "g", self.service.vault_epoch()).unwrap();
        value["job"].clone()
    }
    fn counts(&self) -> (i64, i64) {
        self.service.store_guard().unwrap().conn.query_row(
            "SELECT (SELECT COUNT(*) FROM usage_records),coalesce((SELECT byte_offset FROM usage_scan_cursors),0)",
            [],|r|Ok((r.get(0)?,r.get(1)?))).unwrap()
    }
    fn fail_second_batch(&self) {
        self.service
            .commit(|s| {
                s.conn
                    .execute_batch(
                        "CREATE TRIGGER stop_later BEFORE INSERT ON usage_records
                    WHEN NEW.request_id='req-80' BEGIN SELECT RAISE(ABORT,'unit');END;",
                    )
                    .unwrap();
                Ok(())
            })
            .unwrap();
    }
    fn enable(&self) {
        self.service
            .commit(|s| {
                s.conn.execute_batch("DROP TRIGGER stop_later;").unwrap();
                Ok(())
            })
            .unwrap();
    }
}

#[test]
fn r154_split_commits_keep_an_exact_cursor_and_no_transcript_or_path_in_progress() {
    let f = Fixture::new(151);
    let response = f.scan("scan-1", json!({}));
    assert!(response.ok, "{response:?}");
    assert_eq!(response.result.as_ref().unwrap()["recordsUpserted"], 151);
    let progress = f.latest();
    assert_eq!(progress["batches"], 3);
    assert_eq!(progress["phase"], "completed");
    let size = fs::metadata(&f.log).unwrap().len();
    assert_eq!(progress["committedBytes"], size.to_string());
    assert_eq!(f.counts(), (151, size as i64));
    let saved =
        serde_json::to_string(&Job::read(&f.service.store_guard().unwrap(), &f.actor).unwrap())
            .unwrap();
    for value in [&progress.to_string(), &saved] {
        for private in [
            "test.jsonl",
            "logs",
            "req-",
            "transcript text",
            f.dir.to_str().unwrap(),
        ] {
            assert!(!value.contains(private));
        }
    }
    assert!(
        !f.scan("scan-2", json!({"resumeTicket":progress["ticket"]}))
            .ok
    );
    fs::rename(&f.dir, f.profile.join("moved")).unwrap();
    let cached = f.scan("scan-1", json!({}));
    assert_eq!(cached.result, response.result);
    assert_eq!(cached.next.as_deref(), Some("idempotent_replay"));
    assert!(!f.scan("scan-1", json!({"provider":"codex"})).ok);
}

#[test]
fn r154_failure_rolls_back_only_the_incomplete_batch_and_resumes_once_after_restart() {
    let mut f = Fixture::new(155);
    f.fail_second_batch();
    assert!(!f.scan("scan-1", json!({})).ok);
    let bytes = (0..64).map(|n| line(n).len()).sum::<usize>();
    assert_eq!(f.counts(), (64, bytes as i64));
    let failed = f.latest();
    assert_eq!(failed["phase"], "failed");
    assert_eq!(failed["batches"], 1);
    assert_eq!(failed["report"]["recordsUpserted"], 64);
    f.enable();
    drop(f.service);
    f.service = OrchestrationService::open_persistent(&f.profile, "g").unwrap();
    assert_eq!(f.latest(), failed);
    assert!(!f.scan("scan-1", json!({})).ok);
    assert!(
        !f.scan(
            "different",
            json!({"accountScope":"other","resumeTicket":failed["ticket"]})
        )
        .ok
    );
    assert!(
        !f.scan(
            "engine",
            json!({"provider":"claude","resumeTicket":failed["ticket"]})
        )
        .ok
    );
    let next = json!({"resumeTicket":failed["ticket"]});
    let done = f.scan("scan-2", next.clone());
    assert!(done.ok, "{done:?}");
    assert_eq!(done.result.unwrap()["recordsUpserted"], 91);
    assert_eq!(f.latest()["phase"], "completed");
    assert_eq!(
        f.counts(),
        (155, fs::metadata(&f.log).unwrap().len() as i64)
    );
    assert!(!f.scan("scan-3", next).ok);
    assert_eq!(
        f.scan("scan-4", json!({})).result.unwrap()["recordsUpserted"],
        0
    );
}

#[test]
fn r154_resume_rechecks_the_real_directory_owner_epoch_and_profile() {
    let f = Fixture::new(100);
    f.fail_second_batch();
    assert!(!f.scan("ticket", json!({})).ok);
    f.enable();
    let at = f.service.vault_epoch();
    let old = f.latest();
    let resume = json!({"resumeTicket":old["ticket"]});
    let other = AuthenticatedPrincipal::desktop_human("viewer", now_ms());
    assert_eq!(
        status(&f.service, &other, "g", at).unwrap()["job"],
        Value::Null
    );
    assert!(
        !f.service
            .execute(&other, f.request("other", resume.clone()))
            .ok
    );
    assert!(status(&f.service, &f.actor, "bad", at).is_err());
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(status(&f.service, &f.actor, "g", at).is_err());
    assert!(!f.scan("locked", resume.clone()).ok);
    f.service.on_vault_unlocked();
    assert!(status(&f.service, &f.actor, "g", at).is_err());
    let prior = f.profile.join("prior");
    fs::rename(&f.dir, &prior).unwrap();
    fs::create_dir(&f.dir).unwrap();
    fs::write(&f.log, line(450)).unwrap();
    assert!(!f.scan("replaced", resume).ok);
    assert_eq!(f.counts().0, 64);
    assert_eq!(f.latest(), old);
    let backup = f.profile.join("proof.db");
    f.service
        .store_guard()
        .unwrap()
        .backup_to_path(&backup)
        .unwrap();
    let snapshot = rusqlite::Connection::open(backup).unwrap();
    let count: i64 = snapshot
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key GLOB 'usage.import.v1.*'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn r154_tail_detects_rewritten_records_and_half_lines_are_not_committed() {
    let f = Fixture::new(81);
    fs::OpenOptions::new()
        .append(true)
        .open(&f.log)
        .unwrap()
        .write_all(b"unfinished")
        .unwrap();
    let before = f.scan("previous", json!({})).result.unwrap();
    assert_eq!(before["partialLinesDeferred"], 1);
    let (_, offset) = f.counts();
    assert_eq!(offset + 10, fs::metadata(&f.log).unwrap().len() as i64);
    let mut now = (0..80).map(line).collect::<String>();
    now.push_str(&line(99));
    now.push_str(&line(100));
    fs::write(&f.log, now).unwrap();
    let fresh = f.scan("next", json!({})).result.unwrap();
    assert_eq!(fresh["recordsUpserted"], 82);
    assert_eq!(f.counts().0, 83);
    let generation: i64 = f
        .service
        .store_guard()
        .unwrap()
        .conn
        .query_row("SELECT generation FROM usage_scan_cursors", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(generation, 2);
}

// Exercise the actual writer and the cancellation dispatch between batches
// without any background process, timers, sockets, or external transcripts.
struct CancelAtFirst<'a>(Writer<'a>);

impl Sink for CancelAtFirst<'_> {
    fn cursor(&self, account: &str, file: &str) -> Result<Option<Cursor>> {
        self.0.cursor(account, file)
    }
    fn write(&mut self, batch: &Batch<'_>, report: &ScanReport) -> Result<()> {
        self.0.write(batch, report)?;
        assert_eq!(self.0.job.batches, 1);
        let service = self.0.owner;
        service.commit(|s|{
            s.conn.execute("INSERT INTO settings(key,value_json,updated_at) VALUES('approval-between-batches','1',5)",[]).unwrap();
            Ok(())
        })?;
        let actor = self.0.actor;
        assert_eq!(
            status(service, actor, "g", self.0.epoch)?["job"]["phase"],
            "running"
        );
        let cancel = OrchestrationRequest {
            protocol: ORCHESTRATION_PROTOCOL_V1.into(),
            command: "usage.scan_cancel".into(),
            request_id: "cancel-now".into(),
            params: json!({"scanRequestId":self.0.job.request}),
        };
        assert_eq!(
            service.execute(actor, cancel).result.unwrap()["cancelRequested"],
            true
        );
        assert_eq!(
            status(service, actor, "g", self.0.epoch)?["job"]["phase"],
            "cancelling"
        );
        Ok(())
    }
}

#[test]
fn r154_cancel_after_one_batch_allows_an_intervening_writer_and_requires_new_consent() {
    let f = Fixture::new(140);
    let root = Directory::new(&f.dir).unwrap();
    let guard = f.service.scan_jobs.begin(&f.actor, "active").unwrap();
    let stop = guard.token();
    let job = Job {
        generation: "g".into(),
        instance: f.service.instance_id().into(),
        request: "active".into(),
        provider: "auto".into(),
        ticket: Uuid::new_v4().to_string(),
        phase: Phase::Running,
        batches: 0,
        bytes: 0,
        updated: now_ms(),
        report: ScanReport::default(),
        source: hex::encode(Sha256::digest(
            json!([root.path, root.identity, "default", "auto"]).to_string(),
        )),
    };
    f.service.commit(|s| job.write(s, &f.actor)).unwrap();
    let mut sink = CancelAtFirst(Writer {
        job,
        actor: &f.actor,
        owner: &f.service,
        epoch: f.service.vault_epoch(),
        stop: &stop,
    });
    let result = reader::walk(&mut sink, &root, "default", "auto", &stop, now_ms());
    let (_, wire, _) = sink.0.finish(result).unwrap();
    assert_eq!(wire["cancelled"], true);
    assert_eq!(wire["recordsUpserted"], 64);
    assert_eq!(f.counts().0, 64);
    assert_eq!(f.latest()["phase"], "cancelled");
    drop(guard);
    let fresh = f.scan("after-cancel", json!({"resumeTicket":f.latest()["ticket"]}));
    assert_eq!(fresh.result.unwrap()["recordsUpserted"], 76);
    assert_eq!(f.counts().0, 140);
}

#[test]
fn r154_a_lost_job_is_interrupted_and_stale_batches_cannot_overwrite_a_later_cursor() {
    let f = Fixture::new(10);
    assert!(f.scan("complete", json!({})).ok);
    let mut old = Job::read(&f.service.store_guard().unwrap(), &f.actor)
        .unwrap()
        .unwrap();
    old.phase = Phase::Running;
    old.instance = "previous".to_owned();
    f.service.commit(|s| old.write(s, &f.actor)).unwrap();
    let lost = f.latest();
    assert_eq!(lost["phase"], "interrupted");
    let ticket = lost["ticket"].clone();
    let file = file_identity_for_test(&f.log);
    f.service
        .commit(|s| {
            let known = Cursor::load(s, "default", &file)?.unwrap();
            let mut newer = known.clone();
            newer.updated += 1;
            let batch = Batch {
                scope: "default",
                file: &file,
                expected: Some(&known),
                next: &newer,
                first_total: None,
                inputs: &[],
                previous_keys: &[],
                bytes: 0,
            };
            batch.commit(s)?;
            assert!(batch.commit(s).is_err());
            assert_eq!(Cursor::load(s, "default", &file)?, Some(newer));
            Ok(())
        })
        .unwrap();
    fs::OpenOptions::new()
        .append(true)
        .open(&f.log)
        .unwrap()
        .write_all(line(10).as_bytes())
        .unwrap();
    assert_eq!(
        f.scan("after-crash", json!({"resumeTicket":ticket}))
            .result
            .unwrap()["recordsUpserted"],
        1
    );
    assert_eq!(f.counts().0, 11);
}

fn file_identity_for_test(path: &Path) -> String {
    crate::orchestration::local_document::file_identity(&fs::File::open(path).unwrap()).unwrap()
}

#[test]
fn r154_preflight_rejects_changed_objects_without_advancing_the_cursor() {
    let f = Fixture::new(2);
    let id = Uuid::new_v4().to_string();
    let at = f.service.vault_epoch();
    let check = |path: &Path, actor: &AuthenticatedPrincipal, epoch: u64| {
        check_directory(&f.service, actor, "g", epoch, path.to_str().unwrap(), &id)
    };
    assert!(check(&f.log, &f.actor, at).is_err());
    assert!(check(Path::new("logs"), &f.actor, at).is_err());
    let checked = check(&f.dir, &f.actor, at).unwrap();
    assert_eq!(checked["windowLabel"], "main");
    assert_eq!(checked["requestId"], id);
    assert!(!checked.to_string().contains("logs"));
    assert_eq!(f.counts(), (0, 0));
    let other = AuthenticatedPrincipal::desktop_human("second", now_ms());
    let extra = json!({"directoryReview":checked["review"]});
    assert!(
        !f.service
            .execute(&other, f.request("other", extra.clone()))
            .ok
    );
    fs::rename(&f.dir, f.profile.join("saved")).unwrap();
    fs::create_dir(&f.dir).unwrap();
    fs::write(&f.log, line(20)).unwrap();
    assert!(!f.scan("replacement", extra).ok);
    let latest = check(&f.dir, &f.actor, at).unwrap();
    assert_ne!(checked["review"], latest["review"]);
    f.service.on_vault_locked(now_ms()).unwrap();
    assert!(check(&f.dir, &f.actor, at).is_err());
    f.service.on_vault_unlocked();
    assert!(
        !f.scan("stale", json!({"directoryReview":latest["review"]}))
            .ok
    );
    assert_eq!(f.counts(), (0, 0));
    let verified = check(&f.dir, &f.actor, f.service.vault_epoch()).unwrap();
    assert!(
        f.scan("fresh", json!({"directoryReview":verified["review"]}))
            .ok
    );
    assert_eq!(f.counts().0, 1);
}
