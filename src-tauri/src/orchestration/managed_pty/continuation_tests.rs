use super::*;

const NOTE: &str = "Explain the next public sample";

fn multiple(n: u8) -> Value {
    let mut item = config("aider");
    item["maxInputs"] = json!(n);
    item
}

impl Fixture {
    fn first(limit: Option<u128>, max: u8) -> Self {
        let f = Self::with_config(false, multiple(max), limit);
        let first = f.inspect();
        assert_eq!(first["maxInputs"], max);
        assert_eq!(first["writtenCount"], 0);
        assert_eq!(first["canPropose"], false);
        assert_eq!(first["turnNano"], json!(limit.map(|_| "10")));
        let sent = f.call("main", decide(&first, "send")).unwrap();
        assert_eq!(sent["ordinal"], 1);
        f
    }

    fn more(&self, output: &str) {
        self.memory
            .output
            .lock()
            .unwrap()
            .extend_from_slice(output.as_bytes());
    }

    fn propose(&self, view: &Value, note: &str) -> Result<Value> {
        let request = serde_json::from_value(json!({
            "generation":"g","taskId":self.session.task,"dispatchId":self.session.dispatch,
            "propose":{"review":view["review"],"prompt":note},
        }))
        .unwrap();
        execute(&self.owner, "main", self.session.vault, request)
    }

    fn following(&self) -> Value {
        self.more("Ready again.\n");
        let second = self.inspect();
        assert_eq!(second["canPropose"], true);
        assert_eq!(second["canSend"], false);
        assert!(second["prompt"].is_null());
        self.propose(&second, NOTE).unwrap()
    }

    fn reserved(&self) -> String {
        self.owner
            .store_guard()
            .unwrap()
            .query_budget_status(&format!("run:{}", self.session.run))
            .unwrap()
            .reserved_nano
    }
}

#[test]
fn r170_default_is_one_line_and_review_changes_with_the_configured_bound() {
    let legacy = config("aider");
    let _config = Catalog::use_config(json!([legacy]));
    let preset = pty_catalog::target(AGENT).unwrap();
    assert_eq!(serde_json::to_value(&preset).unwrap(), legacy);
    assert_eq!(preset.max_inputs(), 1);
    assert!(pty_catalog::projection()[0].get("maxInputs").is_none());
    for invalid in [0, 9, 255] {
        let _invalid = Catalog::use_config(json!([multiple(invalid)]));
        assert!(pty_catalog::projection().is_empty());
    }
    let _only = Catalog::use_config(json!([multiple(8)]));
    assert_eq!(pty_catalog::projection()[0]["maxInputs"], 8);
    assert_ne!(
        pty_catalog::target(AGENT).unwrap().binding(),
        preset.binding()
    );
    let f = Fixture::first(None, 1);
    f.more("Another visible prompt");
    let next = f.inspect();
    assert_eq!(next["canPropose"], false);
    assert!(f.propose(&next, NOTE).is_err());
}

#[test]
fn r170_second_line_requires_fresh_text_a_separate_review_and_an_exact_effect_history() {
    let f = Fixture::first(Some(20), 2);
    let first = f.inspect();
    assert_eq!(first["canPropose"], false);
    assert!(f.propose(&first, NOTE).is_err());
    f.more(&format!("{PROMPT}\r\n\x1b]133;A\x07\x1b[31m\t"));
    assert_eq!(f.inspect()["canPropose"], false);
    let preview = f.following();
    assert_eq!(preview["canSend"], true);
    assert_eq!(preview["canPropose"], false);
    assert_eq!(preview["writtenCount"], 1);
    assert_eq!(preview["prompt"], NOTE);
    assert_eq!(f.reserved(), "10");
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
    let answer = decide(&preview, "send");
    assert!(f.call("other", answer.clone()).is_err());
    let response = f.call("main", answer.clone()).unwrap();
    assert_eq!(response["ordinal"], 2);
    assert_eq!(response["status"], "written");
    assert_eq!(f.reserved(), "20");
    assert!(f.call("main", answer).is_err());
    assert_eq!(*f.memory.writes.lock().unwrap(), [PROMPT, NOTE]);
    f.more("\nReady for another line.\n");
    let capped = f.inspect();
    assert_eq!(capped["writtenCount"], 2);
    assert_eq!(capped["canSend"], false);
    assert_eq!(capped["canPropose"], false);
    assert!(f.propose(&capped, NOTE).is_err());
    f.exited(0);
    let done = f.inspect();
    let result = f.call("main", decide(&done, "accept")).unwrap();
    assert_eq!(result["writtenCount"], 2);
    assert_eq!(result["outcome"], "succeeded");
    let s = f.owner.store_guard().unwrap();
    let events: String = s
        .conn
        .query_row(
            "SELECT group_concat(projection_json) FROM events WHERE event_type LIKE 'pty.%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!events.contains(NOTE) && !events.contains("Ready for another"));
    assert!(events.contains("pty-line-2"));
}

#[test]
fn r170_late_output_unsafe_lines_configuration_and_revocation_invalidate_further_input() {
    let f = Fixture::first(None, 3);
    f.more("ready for review");
    for invalid in [
        "",
        "\n",
        "    ",
        "prefix\nnext",
        "Bearer not-real",
        "/exit",
        "!command",
        "\u{202e}note",
        &"a".repeat(1025),
    ] {
        let view = f.inspect();
        assert!(f.propose(&view, invalid).is_err());
    }
    let proposal = f.inspect();
    assert!(f.call("main", decide(&proposal, "send")).is_err());
    f.more("changed");
    assert!(f.propose(&proposal, NOTE).is_err());
    let preview = f.following();
    f.more("changed again");
    assert!(f.call("main", decide(&preview, "send")).is_err());
    let next = f.following();
    let _different = Catalog::use_config(json!([multiple(4)]));
    assert!(f.call("main", decide(&next, "send")).is_err());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
    let f = Fixture::first(None, 2);
    let next = f.following();
    f.owner.on_vault_locked(now_ms()).unwrap();
    f.owner.on_vault_unlocked();
    assert!(f.call("main", decide(&next, "send")).is_err());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
    assert!(f.session.panel.lock().unwrap().ticket.is_none());
}

#[test]
fn r170_refused_turn_does_not_block_running_task_or_consume_additional_budget() {
    let f = Fixture::first(Some(15), 2);
    let request = f.following();
    assert!(f.call("main", decide(&request, "send")).is_err());
    assert_eq!(f.reserved(), "10");
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
    let s = f.owner.store_guard().unwrap();
    let counts:(i64,i64,i64)=s.conn.query_row(
        "SELECT (SELECT count(*) FROM budget_blocks),(SELECT count(*) FROM effects WHERE kind='pty.input'),(SELECT count(*) FROM tasks WHERE state='running')",
        [],|r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).unwrap();
    assert_eq!(counts, (0, 1, 1));
    drop(s);
    f.exited(0);
    let done = f.inspect();
    assert_eq!(
        f.call("main", decide(&done, "accept")).unwrap()["writtenCount"],
        1
    );
}

#[test]
fn r170_a_scheduler_turn_name_cannot_authorize_a_line_or_alter_prior_effects() {
    let f = Fixture::first(Some(50), 4);
    let next = f.following();
    let result = f.owner.commit(|s| {
        let reserved = s.reserve_dispatch_budget_if_configured(
            &f.session.run,
            &f.session.task,
            &f.session.dispatch,
            "pty-line-2",
            now_ms(),
        )?;
        assert!(!reserved);
        Err::<(), _>(denied())
    });
    assert!(result.is_err());
    let s = f.owner.store_guard().unwrap();
    s.conn
        .execute(
            "UPDATE effects SET request_id='foreign' WHERE kind='pty.input'",
            [],
        )
        .unwrap();
    drop(s);
    assert!(f.call("main", decide(&next, "send")).is_err());
    assert_eq!(f.reserved(), "10");
    f.exited(0);
    let end = f.inspect();
    assert!(f.call("main", decide(&end, "accept")).is_err());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
}

#[test]
fn r170_short_second_write_holds_both_reservations_and_prevents_success() {
    let mut f = Fixture::first(Some(30), 3);
    let view = f.following();
    f.memory.partial = true;
    f.session.panel.lock().unwrap().master = Some(Box::new(f.memory.clone()));
    let receipt = f.call("main", decide(&view, "send")).unwrap();
    assert_eq!(receipt["status"], "unknown");
    assert_eq!(receipt["ordinal"], 2);
    assert_eq!(f.reserved(), "20");
    f.more("ready?");
    assert_eq!(f.inspect()["canPropose"], false);
    f.exited(0);
    let view = f.inspect();
    assert_eq!(view["writtenCount"], 1);
    assert_eq!(view["canAccept"], false);
    assert!(f.call("main", decide(&view, "accept")).is_err());
    assert_eq!(
        f.call("main", decide(&view, "fail")).unwrap()["outcome"],
        "failed"
    );
}

struct LateOutput {
    memory: Memory,
    reads: std::sync::atomic::AtomicUsize,
}
impl terminal::Endpoint for LateOutput {
    fn drain_into(&self, screen: &mut screen::Screen) -> Result<terminal::ReadStatus> {
        if self.reads.fetch_add(1, Ordering::AcqRel) == 1 {
            screen.push(b"new output after the intent")?;
        }
        self.memory.drain_into(screen)
    }
    fn send_line(&self, text: &str) -> io::Result<usize> {
        self.memory.send_line(text)
    }
}

#[test]
fn r170_prewrite_change_releases_only_the_new_hold_and_requires_another_preview() {
    let f = Fixture::first(Some(25), 2);
    let proposed = f.following();
    f.session.panel.lock().unwrap().master = Some(Box::new(LateOutput {
        memory: f.memory.clone(),
        reads: std::sync::atomic::AtomicUsize::new(0),
    }));
    assert!(f.call("main", decide(&proposed, "send")).is_err());
    assert_eq!(f.reserved(), "10");
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
    assert!(f.call("main", decide(&proposed, "send")).is_err());
    let fresh = f.inspect();
    assert_eq!(fresh["writtenCount"], 1);
    assert_eq!(fresh["canPropose"], true);
    assert!(
        fresh["text"]
            .as_str()
            .unwrap()
            .contains("new output after the intent")
    );
    let reviewed = f.propose(&fresh, NOTE).unwrap();
    assert_eq!(
        f.call("main", decide(&reviewed, "send")).unwrap()["ordinal"],
        2
    );
    assert_eq!(f.reserved(), "20");
    assert_eq!(f.memory.writes.lock().unwrap().len(), 2);
}

#[test]
fn r170_each_authorized_line_has_a_distinct_intent_and_all_eight_count_against_the_limit() {
    let f = Fixture::first(Some(80), 8);
    let mut operations = std::collections::BTreeSet::new();
    for ordinal in 2..=8 {
        let next = f.following();
        let answer = decide(&next, "send");
        let receipt = f.call("main", answer.clone()).unwrap();
        assert_eq!(receipt["ordinal"], ordinal);
        assert!(operations.insert(receipt["operationId"].as_str().unwrap().to_owned()));
        assert!(f.call("main", answer).is_err());
        assert_eq!(f.reserved(), (10 * ordinal).to_string());
    }
    f.more("Additional pending output");
    let view = f.inspect();
    assert_eq!(view["canPropose"], false);
    assert_eq!(view["writtenCount"], 8);
    assert!(f.propose(&view, NOTE).is_err());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 8);
}

#[test]
fn r264_reopening_a_live_dispatch_rotates_review_and_preserves_only_its_current_screen() {
    let f = Fixture::with_config(false, multiple(2), Some(20));
    assert_eq!(pty_catalog::projection()[0]["viewport"], true);
    let first = f.inspect();
    assert_eq!(first["viewport"]["rows"][0], "ready");
    f.more("\r\x1b[K");
    let erased = f.inspect();
    assert_eq!(erased["text"], "ready");
    assert_eq!(erased["viewport"]["rows"][0], "");
    assert_eq!(erased["canSend"], false);
    assert!(f.call("main", decide(&first, "send")).is_err());
    f.more("\x1b[?1049h\x1b[2;1Howner");
    let alternate = f.inspect();
    let reopened = f.inspect();
    assert_eq!(reopened["viewport"], alternate["viewport"]);
    assert_eq!(reopened["viewport"]["rows"][1], "owner");
    assert_eq!(reopened["viewport"]["alternate"], true);
    assert_ne!(reopened["review"], alternate["review"]);
    assert!(f.call("main", decide(&alternate, "send")).is_err());
    assert!(f.memory.writes.lock().unwrap().is_empty());
    f.call("main", decide(&reopened, "send")).unwrap();
    f.more("\x1b[2;1Howner\x1b[?25l");
    assert_eq!(f.inspect()["canPropose"], false);
    f.more("\x1b[2J\x1b[H");
    assert_eq!(f.inspect()["canPropose"], false);
    f.more("\x1b[1;1Hnext?");
    let later = f.inspect();
    assert_eq!(later["canPropose"], true);
    let preview = f.propose(&later, NOTE).unwrap();
    assert_eq!(preview["viewport"], later["viewport"]);
    f.more("\x1b[?25h");
    assert!(f.call("main", decide(&preview, "send")).is_err());
    assert_eq!(f.reserved(), "10");
    let panel = f.session.panel.lock().unwrap();
    assert!(!panel.screen.display.blank());
    drop(panel);
    f.owner.on_vault_locked(now_ms()).unwrap();
    assert!(f.session.panel.lock().unwrap().screen.display.blank());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
}
