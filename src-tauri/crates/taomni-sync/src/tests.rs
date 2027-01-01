use super::*;
use std::cell::RefCell;

#[derive(Default)]
struct Device(RefCell<Document>);
impl Replica for Device {
    fn read(&self, _: &Connection, _: &Key) -> Result<Document> {
        Ok(self.0.borrow().clone())
    }
    fn write(&self, _: &Connection, _: &Key, _: &Document, doc: &Document) -> Result<Vec<String>> {
        self.0.replace(doc.clone());
        Ok(vec![])
    }
    fn describe(&self, id: &str, _: &Fields, _: &str, value: &str) -> Result<(String, String)> {
        Ok((id.into(), value.into()))
    }
}

struct Client {
    key: Key,
    db: Connection,
    dev: Device,
}
impl Client {
    fn new(code: &str) -> Self {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("BEGIN IMMEDIATE").unwrap();
        Self {
            key: Key::parse(Kind::Notes, code).unwrap(),
            dev: Device::default(),
            db,
        }
    }
    fn change(&self, name: &str, value: &str) {
        self.dev
            .0
            .borrow_mut()
            .entry("note".into())
            .or_default()
            .insert(name.into(), value.into());
    }
    fn run(&self, a: Action) -> Outcome {
        let wire = serde_json::to_value(a).unwrap();
        run(
            &self.dev,
            &self.db,
            &self.key,
            serde_json::from_value(wire).unwrap(),
        )
        .unwrap()
    }
    fn receive(&self, p: &Packet) {
        self.run(Action::Receive {
            packet: Packet {
                op: p.op,
                data: p.data.clone(),
            },
        });
    }
    fn plan(&self, approval: Option<Approval>) -> Outcome {
        let listed = self.run(Action::Status).known;
        self.run(Action::Plan { listed, approval })
    }
    fn apply(&self, choices: &[usize]) -> Option<Packet> {
        let review = self.plan(None).review.unwrap();
        assert_eq!(review.conflicts.len(), choices.len());
        let out = self.plan(Some(Approval {
            proof: review.proof,
            choices: choices
                .iter()
                .copied()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v))
                .collect(),
        }));
        if let Some(p) = &out.pending {
            self.run(Action::Ack { op: p.op });
        }
        out.pending
    }
}

#[test]
fn verifying_migration_preserves_offline_records_and_the_pending_outbox() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    let b = Client::new(&code);
    a.change("body", "first");
    let original = a.apply(&[]).unwrap();
    b.receive(&original);
    b.apply(&[]);
    b.change("body", "remote");
    let remote = b.apply(&[]).unwrap();
    a.change("body", "offline");
    let preview = a.plan(None).review.unwrap();
    let outbox = a
        .plan(Some(Approval {
            proof: preview.proof,
            ..Default::default()
        }))
        .pending
        .unwrap();
    let changes = a.db.total_changes();
    let verified = a.run(Action::Verify {
        packet: Packet {
            op: remote.op,
            data: remote.data.clone(),
        },
    });
    assert_eq!(verified.known, BTreeSet::from([original.op, remote.op]));
    assert!(verified.pending.is_none() && verified.review.is_none() && verified.changed.is_empty());
    let wrong = Action::Verify {
        packet: Packet {
            op: remote.op,
            data: original.data,
        },
    };
    assert!(run(&a.dev, &a.db, &a.key, wrong).is_err());
    let state = a.run(Action::Status);
    assert_eq!(state.known, BTreeSet::from([original.op, outbox.op]));
    assert_eq!(state.pending.unwrap().data, outbox.data);
    assert_eq!(a.dev.0.borrow()["note"]["body"], "offline");
    assert_eq!(a.db.total_changes(), changes);
}

#[test]
fn disconnected_edits_converge_and_conflicts_require_fresh_review() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    let b = Client::new(&code);
    a.change("title", "one");
    a.change("body", "first");
    let seed = a.apply(&[]).unwrap();
    b.receive(&seed);
    b.receive(&seed);
    assert!(b.apply(&[]).is_none());
    a.change("title", "two");
    b.change("body", "second");
    let pa = a.apply(&[]).unwrap();
    let pb = b.apply(&[]).unwrap();
    b.receive(&pa);
    a.receive(&pb);
    let together = a.apply(&[]).unwrap();
    b.receive(&together);
    assert!(b.apply(&[]).is_none());
    assert_eq!(a.dev.0, b.dev.0);
    assert_eq!(b.dev.0.borrow()["note"]["title"], "two");
    assert_eq!(b.dev.0.borrow()["note"]["body"], "second");
    a.change("body", "A");
    b.change("body", "B");
    b.receive(&a.apply(&[]).unwrap());
    let review = b.plan(None).review.unwrap();
    assert_eq!(review.conflicts[0].options, ["B", "A"]);
    assert!(review.conflicts[0].sources[0].is_none());
    assert!(review.conflicts[0].sources[1].is_some());
    let listed = b.run(Action::Status).known;
    b.change("body", "B+");
    let bad = Action::Plan {
        listed,
        approval: Some(Approval {
            proof: review.proof,
            ..Default::default()
        }),
    };
    assert_eq!(
        run(&b.dev, &b.db, &b.key, bad).err().unwrap(),
        "STALE_REVIEW"
    );
    let chosen = b.apply(&[1]).unwrap();
    a.receive(&chosen);
    assert!(a.apply(&[]).is_none());
    assert_eq!(a.dev.0, b.dev.0);
    a.dev.0.borrow_mut().clear();
    assert_eq!(a.plan(None).review.unwrap().removals, 1);
    b.change("body", "still here");
    b.receive(&a.apply(&[]).unwrap());
    assert_eq!(b.plan(None).review.unwrap().conflicts[0].field, LIVE);
    a.receive(&b.apply(&[0]).unwrap());
    a.apply(&[]);
    assert_eq!(a.dev.0.borrow()["note"]["body"], "still here");
}

#[test]
fn pending_replay_authentication_and_history_gaps() {
    let code = Key::generate(Kind::Notes).unwrap();
    assert!(Key::parse(Kind::Totp, &code).is_err());
    let a = Client::new(&code);
    a.change("body", "private document");
    let proof = a.plan(None).review.unwrap().proof;
    let p = a
        .plan(Some(Approval {
            proof,
            ..Default::default()
        }))
        .pending
        .unwrap();
    assert!(!p.data.contains("private document"));
    assert_eq!(a.run(Action::Status).pending.unwrap().data, p.data);
    let other = Client::new(&Key::generate(Kind::Notes).unwrap());
    assert!(other.key.unpack(&p).is_err());
    let mut wrong = Packet {
        op: Uuid::new_v4(),
        data: p.data.clone(),
    };
    assert!(a.key.unpack(&wrong).is_err());
    wrong.op = p.op;
    wrong.data.pop();
    assert!(a.key.unpack(&wrong).is_err());
    a.run(Action::Ack { op: p.op });
    let missing = Action::Plan {
        listed: BTreeSet::new(),
        approval: None,
    };
    assert_eq!(
        run(&a.dev, &a.db, &a.key, missing).err().unwrap(),
        "HISTORY_MISSING"
    );
    assert!(a.apply(&[]).is_none());
}

#[test]
fn notes_merge_disjoint_hunks_before_and_after_offline_commits() {
    for committed in [false, true] {
        let code = Key::generate(Kind::Notes).unwrap();
        let a = Client::new(&code);
        let b = Client::new(&code);
        a.change("body", "first\nsecond\nthird");
        b.receive(&a.apply(&[]).unwrap());
        b.apply(&[]);
        a.change("body", "A\nsecond\nthird");
        b.change("body", "first\nsecond\nB");
        if committed {
            b.apply(&[]);
        }
        b.receive(&a.apply(&[]).unwrap());
        assert_eq!(b.plan(None).review.unwrap().merged_bodies, 1);
        a.receive(&b.apply(&[]).unwrap());
        a.apply(&[]);
        assert_eq!(a.dev.0.borrow()["note"]["body"], "A\nsecond\nB");
        a.change("body", "A\nleft\nB");
        b.change("body", "A\nright\nB");
        b.receive(&a.apply(&[]).unwrap());
        let review = b.plan(None).review.unwrap();
        assert_eq!(review.conflicts[0].base.as_deref(), Some("A\nsecond\nB"));
        assert_eq!(b.dev.0.borrow()["note"]["body"], "A\nright\nB");
    }
}

impl Client {
    fn advance(&self) -> Outcome {
        let preview = self.plan(None).review.unwrap();
        let out = self.run(Action::Advance {
            listed: self.run(Action::Status).known,
            proof: preview.proof,
        });
        if let Some(packet) = &out.pending {
            self.run(Action::Ack { op: packet.op });
        }
        out
    }
    fn put(&self, id: &str, value: &str) {
        self.dev
            .0
            .borrow_mut()
            .insert(id.into(), Fields::from([("body".into(), value.into())]));
    }
    fn value(&self, id: &str) -> String {
        self.dev.0.borrow()[id]["body"].clone()
    }
}

#[test]
fn partial_pass_transfers_unrelated_edits_in_both_directions_without_resolving_notes() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    let b = Client::new(&code);
    a.put("n:conflict", "original");
    a.put("n:delete", "keep");
    let root = a.apply(&[]).unwrap();
    b.receive(&root);
    b.apply(&[]);
    a.put("n:conflict", "A");
    a.put("n:other", "new on A");
    let pa = a.apply(&[]).unwrap();
    b.put("n:conflict", "B");
    b.put("n:b", "new on B");
    b.dev.0.borrow_mut().remove("n:delete");
    b.receive(&pa);
    let out = b.advance();
    assert_eq!(out.review.unwrap().deferred, 2);
    assert_eq!(b.value("n:conflict"), "B");
    assert_eq!(b.value("n:other"), "new on A");
    assert!(!b.dev.0.borrow().contains_key("n:delete"));
    let partial = out.pending.unwrap();
    let packet = b.key.unpack(&partial).unwrap();
    assert!(!packet.parents.contains(&pa.op));
    assert_eq!(packet.visible()["n:conflict"]["body"], "original");
    assert_eq!(packet.visible()["n:delete"]["body"], "keep");
    assert!(b.advance().pending.is_none());
    a.receive(&partial);
    let joined = a.apply(&[]).unwrap();
    assert_eq!(a.value("n:b"), "new on B");
    assert_eq!(a.value("n:conflict"), "A");
    b.receive(&joined);
    let review = b.plan(None).review.unwrap();
    assert_eq!(review.conflicts.len(), 1);
    assert_eq!(review.removals, 1);
    let resolved = b.apply(&[0]).unwrap();
    a.receive(&resolved);
    a.apply(&[]);
    assert_eq!(a.value("n:conflict"), "B");
    assert_eq!(a.dev.0, b.dev.0);
}

#[test]
fn remote_tombstone_waits_but_does_not_stop_new_local_items() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    let b = Client::new(&code);
    a.put("n:keep", "original");
    b.receive(&a.apply(&[]).unwrap());
    b.apply(&[]);
    a.dev.0.borrow_mut().clear();
    b.receive(&a.apply(&[]).unwrap());
    b.put("n:other", "outgoing");
    let pending = b.advance().pending.unwrap();
    assert_eq!(b.value("n:keep"), "original");
    assert_eq!(b.plan(None).review.unwrap().deletions, 1);
    a.receive(&pending);
    a.apply(&[]);
    assert_eq!(a.value("n:other"), "outgoing");
    assert!(!a.dev.0.borrow().contains_key("n:keep"));
}

#[test]
fn restore_is_bound_to_a_clean_checkpoint_and_preserves_both_versions() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    a.put("n:1", "before");
    let first = a.apply(&[]).unwrap();
    a.put("n:1", "after");
    a.put("n:2", "added");
    let second = a.apply(&[]).unwrap();
    let restore = |proof: Option<String>| {
        run(
            &a.dev,
            &a.db,
            &a.key,
            Action::Restore {
                listed: a.run(Action::Status).known,
                packet: Packet {
                    op: first.op,
                    data: first.data.clone(),
                },
                proof,
            },
        )
    };
    let plan = restore(None).unwrap().review.unwrap();
    assert_eq!(
        (plan.snapshot_count, plan.updates, plan.deletions),
        (Some(1), 1, 1)
    );
    assert_eq!(a.value("n:1"), "after");
    a.put("n:1", "unsent");
    assert_eq!(
        restore(Some(plan.proof.clone())).err().as_deref(),
        Some("SYNC_FIRST")
    );
    a.put("n:1", "after");
    assert_eq!(
        restore(Some("old".into())).err().as_deref(),
        Some("STALE_REVIEW")
    );
    let result = restore(Some(plan.proof)).unwrap();
    assert_eq!(a.value("n:1"), "before");
    assert_eq!(a.dev.0.borrow().len(), 1);
    let packet = result.pending.unwrap();
    assert_ne!(packet.op, first.op);
    assert_ne!(packet.op, second.op);
    assert_eq!(
        a.key.unpack(&packet).unwrap().parents,
        BTreeSet::from([first.op, second.op])
    );
    assert_eq!(restore(None).err().as_deref(), Some("PENDING_WRITES"));
}

#[test]
fn unrelated_rows_can_continue_to_change_while_one_conflict_is_open() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    let b = Client::new(&code);
    a.put("n:blocked", "start");
    b.receive(&a.apply(&[]).unwrap());
    b.apply(&[]);
    a.put("n:blocked", "A");
    b.put("n:blocked", "B");
    for text in ["first", "second", "third"] {
        a.put("n:safe", text);
        b.receive(&a.apply(&[]).unwrap());
        let result = b.advance();
        assert_eq!(b.value("n:safe"), text);
        assert_eq!(b.value("n:blocked"), "B");
        assert_eq!(result.review.unwrap().deferred, 1);
    }
    b.put("n:safe", "edited after receiving");
    let accepted = b.advance().pending.unwrap();
    a.receive(&accepted);
    a.apply(&[]);
    assert_eq!(a.value("n:safe"), "edited after receiving");
    assert_eq!(a.value("n:blocked"), "A");
}

#[test]
fn offline_count_uses_durable_checkpoint_and_does_not_return_content() {
    let code = Key::generate(Kind::Notes).unwrap();
    let a = Client::new(&code);
    a.put("n:1", "initial");
    a.apply(&[]);
    assert_eq!(a.run(Action::LocalChanges).local_changes, 0);
    a.put("n:1", "private");
    a.put("n:2", "secret");
    let fresh = Key::parse(Kind::Notes, &code).unwrap();
    let count = run(&a.dev, &a.db, &fresh, Action::LocalChanges).unwrap();
    assert_eq!(count.local_changes, 2);
    assert!(count.review.is_none() && count.pending.is_none());
    let proof = a.plan(None).review.unwrap().proof;
    let pending = a
        .plan(Some(Approval {
            proof,
            ..Default::default()
        }))
        .pending
        .unwrap();
    assert_eq!(a.run(Action::LocalChanges).local_changes, 1);
    a.run(Action::Ack { op: pending.op });
    assert_eq!(a.run(Action::LocalChanges).local_changes, 0);
}
