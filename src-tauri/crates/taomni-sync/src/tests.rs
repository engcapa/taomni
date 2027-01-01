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
