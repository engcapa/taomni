//! A staged provider transcript stays bound to its original review. Only a
//! completed deletion can be reported again without fresh consent.
use super::super::review::Window;
use super::*;

// Keep both checks next to the actual operations. A stalled filesystem can
// outlast the original approval, including while hashing the staged file.
pub(super) fn unlink_reviewed(
    window: &Window<'_>,
    move_first: bool,
    stage: impl FnOnce() -> bool,
    matches: impl FnOnce() -> bool,
    restore: impl FnOnce(),
    unlink: impl FnOnce() -> bool,
) -> Result<()> {
    window.check()?;
    if move_first && !stage() {
        return Err(denied());
    }
    // If time runs out, leave the staged file in place. Only a newly
    // reviewed and confirmed intent can resume a matching file.
    let verified = matches();
    window.check()?;
    if !verified {
        if move_first {
            // The original NOREPLACE compensation never overwrites a new file.
            restore();
        }
        return Err(denied());
    }
    if !unlink() {
        return Err(denied());
    }
    Ok(())
}

fn complete(
    s: &OrchestrationStore,
    actor: &AuthenticatedPrincipal,
    value: &Value,
    replay: bool,
    clock: &dyn Fn() -> i64,
    remove: impl FnOnce(&str, &Window<'_>, i64) -> Result<Seal>,
) -> Result<()> {
    let run = value["runId"].as_str().ok_or_else(denied)?;
    let intent = value["historyIntent"].as_str().ok_or_else(denied)?;
    let (id, deleted): (String, Option<i64>) = s.conn.query_row(
        "SELECT h.id,h.deleted_at FROM managed_history h JOIN dispatches d ON d.id=h.dispatch_id
         JOIN tasks t ON t.id=d.task_id JOIN runs r ON r.id=t.run_id
         WHERE h.intent=?1 AND h.generation=?2 AND r.id=?3 AND r.coordinator_principal=?4",
        params![intent,s.generation,run,actor.subject], |r| Ok((r.get(0)?, r.get(1)?))
    ).map_err(|_| denied())?;
    let Some((window, now)) = Window::for_file(value, deleted.is_some(), replay, clock)? else {
        return Ok(());
    };
    let seal = remove(&id, &window, now)?;
    // The file is already gone. A later clock tick cannot undo that or
    // justify skipping the durable receipt and retirement of its cursor.
    s.conn
        .execute(
            "DELETE FROM usage_scan_cursors WHERE file_id=?1",
            [format!("{}:{}", seal.device, seal.inode)],
        )
        .map_err(|e| store_err("expire transcript cursor", e))?;
    s.conn
        .execute(
            "UPDATE managed_history SET deleted_at=?2,relative_path=?3 WHERE id=?1",
            params![id, now, format!("expired-{id}")],
        )
        .map_err(|e| store_err("record history deletion", e))?;
    s.append_event(
        Some(run),
        run,
        1,
        "run.history_expired",
        &json!({"intent":intent,"expired":1}),
        now,
    )
    .map_err(|e| store_msg_err(&e))?;
    Ok(())
}

pub(in crate::orchestration) fn finish(
    service: &OrchestrationService,
    actor: &AuthenticatedPrincipal,
    req: &OrchestrationRequest,
    epoch: u64,
    value: &mut Value,
    replay: bool,
) -> Result<()> {
    if value["historyIntent"].as_str().is_none() {
        return Ok(());
    }
    let input: Input = parse_params(&req.params)?;
    let run = input.run_id;
    if actor.channel != "desktop:main"
        || !crate::orchestration::domain_auth::is_desktop_human(actor)
        || actor.audience != "taomni.orchestration.desktop"
        || input.generation != service.generation()
        || input.mode != "apply"
        || input.confirm != Some(true)
        || value["runId"] != run
    {
        return Err(denied());
    }
    let profile = service.data_dir().ok_or_else(denied)?;
    service.commit(|s| {
        complete(s, actor, value, replay, &now_ms, |id, window, now| {
            let policy: Policy = parse_params(&s.retention_setting(POLICY)?.ok_or_else(denied)?)?;
            let after = value["historyAfter"].as_str().ok_or_else(denied)?;
            let manifest = s.retention_manifest(&run, &actor.subject, now, policy, after)?;
            if value["digest"] != manifest.digest()?
                || manifest.rows.len() != 1
                || manifest.rows[0].kind != Kind::History
                || manifest.rows[0].id != id
            {
                return Err(denied());
            }
            let cutoff = now - manifest.policy.usage_days.max(manifest.policy.content_days) * DAY;
            let candidate = eligible(s, &run, cutoff, after)?
                .into_iter()
                .find(|c| c.id == id)
                .ok_or_else(denied)?;
            let root = archive_root(profile, &candidate.dispatch)?;
            let _guard = service.authority_guard("run.retention", epoch)?;
            window.check()?;
            candidate.remove(&root, window)
        })
    })?;
    value["expired"] = json!(1);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const START: i64 = 140 * DAY;
    const END: i64 = START + 300_000;

    fn fixture() -> (OrchestrationStore, AuthenticatedPrincipal, Value) {
        let s = OrchestrationStore::open_in_memory("g").unwrap();
        s.conn.execute_batch(
            "INSERT INTO runs(id,project_id,base_ref,objective,coordinator_principal,lead_agent,policy_version,state,created_at)
                VALUES('run','repo','main','fixture','desktop-human','Codex','v1','archived',1);
             INSERT INTO tasks(id,run_id,title,agent_id,branch,spec_json,requested_scope_json,state,created_at,updated_at)
                VALUES('t','run','title','Codex','main','{}','[]','completed',1,1);
             INSERT INTO dispatches(id,task_id,attempt_seq,agent_id,environment_id,worktree_id,grant_set_id,state,created_at,settled_at)
                VALUES('d','t',1,'Codex','env','wt','grants','settled',1,2);
             INSERT INTO managed_history(id,dispatch_id,generation,relative_path,metadata_json,archived_at,intent)
                VALUES('file','d','g','sessions/archive.jsonl','{}',3,'intent');
             INSERT INTO usage_scan_cursors(account_scope,file_id,generation,byte_offset,prefix_hash,updated_at_ms)
                VALUES('a','10:20',1,8,'hash',1),('a','30:40',1,8,'hash',1);"
        ).unwrap();
        (
            s,
            AuthenticatedPrincipal::desktop_human("main", START),
            json!({"runId":"run","historyIntent":"intent","executeBefore":END}),
        )
    }

    fn check(s: &OrchestrationStore, completed: bool) {
        let (time, name, target, other, events): (Option<i64>, String, bool, bool, i64) = s
            .conn
            .query_row(
                "SELECT deleted_at,relative_path,
                    EXISTS(SELECT 1 FROM usage_scan_cursors WHERE file_id='10:20'),
                    EXISTS(SELECT 1 FROM usage_scan_cursors WHERE file_id='30:40'),
                    (SELECT COUNT(*) FROM events WHERE event_type='run.history_expired')
                 FROM managed_history WHERE intent='intent'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert_eq!(time.is_some(), completed);
        assert_eq!(
            name,
            if completed {
                "expired-file"
            } else {
                "sessions/archive.jsonl"
            }
        );
        assert_eq!(target, !completed);
        assert!(other);
        assert_eq!(events, i64::from(completed));
    }

    fn seal() -> Seal {
        Seal {
            device: 10,
            inode: 20,
            size: 8,
            modified: (1, 0),
            digest: "f".repeat(64),
        }
    }

    #[test]
    fn r2778_pending_intent_cannot_restart_or_run_outside_the_original_window() {
        let (s, actor, value) = fixture();
        for (at, replay) in [(START - 1, false), (END, false), (END - 1, true)] {
            assert!(
                complete(&s, &actor, &value, replay, &|| at, |_, _, _| unreachable!()).is_err()
            );
        }
        for bad in [
            Value::Null,
            json!(-1),
            json!(i64::MIN),
            json!(299_999),
            json!(END.to_string()),
        ] {
            let mut damaged = value.clone();
            damaged["executeBefore"] = bad;
            assert!(
                complete(&s, &actor, &damaged, false, &|| 0, |_, _, _| unreachable!()).is_err()
            );
        }
        check(&s, false);
    }

    #[test]
    fn r2778_expired_before_stage_or_during_hash_keeps_file_and_cursor() {
        for at in [START - 1, END] {
            for already_staged in [false, true] {
                for early in [false, true] {
                    let (s, actor, value) = fixture();
                    let clock = Cell::new(END - 1);
                    let acts = RefCell::new(Vec::new());
                    let result = complete(
                        &s,
                        &actor,
                        &value,
                        false,
                        &|| clock.get(),
                        |_, window, _| {
                            if early {
                                clock.set(at);
                            }
                            unlink_reviewed(
                                window,
                                !already_staged,
                                || {
                                    acts.borrow_mut().push("stage");
                                    true
                                },
                                || {
                                    acts.borrow_mut().push("verify");
                                    clock.set(at);
                                    true
                                },
                                || panic!("leave the matched file in place"),
                                || panic!("no expired unlink"),
                            )?;
                            Ok(seal())
                        },
                    );
                    assert!(result.is_err());
                    let expected = if early {
                        vec![]
                    } else if already_staged {
                        vec!["verify"]
                    } else {
                        vec!["stage", "verify"]
                    };
                    assert_eq!(*acts.borrow(), expected);
                    check(&s, false);
                }
            }
        }
    }

    #[test]
    fn r2778_only_restore_a_newly_staged_mismatch_and_never_unlink_it() {
        for already_staged in [false, true] {
            for at in [START - 1, START, END] {
                let (s, actor, value) = fixture();
                let restored = Cell::new(false);
                let clock = Cell::new(START);
                let result = complete(
                    &s,
                    &actor,
                    &value,
                    false,
                    &|| clock.get(),
                    |_, window, _| {
                        unlink_reviewed(
                            window,
                            !already_staged,
                            || true,
                            || {
                                clock.set(at);
                                false
                            },
                            || restored.set(true),
                            || panic!("identity mismatch"),
                        )?;
                        Ok(seal())
                    },
                );
                assert!(result.is_err());
                assert_eq!(restored.get(), !already_staged && at == START);
                check(&s, false);
            }
        }
    }

    #[test]
    fn r2779_finish_an_effect_started_in_time_and_read_it_back_only_for_the_same_owner() {
        for at in [START, END - 1] {
            let (mut s, actor, value) = fixture();
            let clock = Cell::new(at);
            s.atomic(|s| {
                complete(
                    s,
                    &actor,
                    &value,
                    false,
                    &|| clock.get(),
                    |id, window, _| {
                        assert_eq!(id, "file");
                        unlink_reviewed(
                            window,
                            false,
                            || unreachable!(),
                            || true,
                            || unreachable!(),
                            || {
                                clock.set(END);
                                true
                            },
                        )?;
                        Ok(seal())
                    },
                )
            })
            .unwrap();
            assert_eq!(clock.get(), END);
            check(&s, true);
            // No new time sample, I/O or duplicate event for completed receipts.
            complete(
                &s,
                &actor,
                &value,
                true,
                &|| unreachable!(),
                |_, _, _| unreachable!(),
            )
            .unwrap();
            let mut other = actor.clone();
            other.subject = "other".into();
            assert!(complete(&s, &other, &value, true, &|| END, |_, _, _| unreachable!()).is_err());
            for field in ["runId", "historyIntent"] {
                let mut foreign = value.clone();
                foreign[field] = json!("other");
                assert!(
                    complete(
                        &s,
                        &actor,
                        &foreign,
                        true,
                        &|| END,
                        |_, _, _| unreachable!()
                    )
                    .is_err()
                );
            }
            s.conn
                .execute("UPDATE managed_history SET generation='other'", [])
                .unwrap();
            assert!(complete(&s, &actor, &value, true, &|| END, |_, _, _| unreachable!()).is_err());
            check(&s, true);
        }
    }
}
