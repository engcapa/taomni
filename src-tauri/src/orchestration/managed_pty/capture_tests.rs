//! Exercise the main-window command with the original grant and lease and an
//! in-memory endpoint. No local PTY, OS process or external program is needed.
use super::*;

fn preset() -> Value {
    let mut p = config("aider");
    p["captureBytes"] = json!(65536);
    p
}

fn session() -> Fixture {
    Fixture::with_config(false, preset(), None)
}

fn feed(f: &Fixture, input: &str) {
    f.memory
        .output
        .lock()
        .unwrap()
        .extend_from_slice(input.as_bytes());
}

fn request(f: &Fixture, action: Value) -> Value {
    json!({"generation":"g","taskId":f.session.task,"dispatchId":f.session.dispatch,"capture":action})
}

fn call(f: &Fixture, action: Value) -> Result<Value> {
    execute(
        &f.owner,
        "main",
        f.session.vault,
        serde_json::from_value(request(f, action)).unwrap(),
    )
}

fn open(view: &Value, query: &str) -> Value {
    json!({"kind":"open","review":view["review"],"query":query})
}

fn step(page: &Value, kind: &str) -> Value {
    json!({"kind":kind,"cursor":page["cursor"]})
}

#[test]
fn r831_capture_is_a_distinct_host_opt_in_for_every_fixed_terminal_preset() {
    let all = crate::orchestration::adapters::agent_catalog();
    let rows: Vec<_> = all
        .iter()
        .filter(|v| v.transport == "pty")
        .map(|v| config(v.id))
        .collect();
    assert_eq!(rows.len(), 37);
    let original = {
        let _hold = Catalog::use_config(json!(&rows));
        pty_catalog::projection()
    };
    let mut extended = rows.clone();
    for p in &mut extended {
        p["captureBytes"] = json!(65536);
    }
    {
        let _hold = Catalog::use_config(json!(extended));
        let approved = pty_catalog::projection();
        assert_eq!(approved.len(), 37);
        for (old, new) in original.iter().zip(approved) {
            assert!(old.get("captureBytes").is_none());
            assert_eq!(new["captureBytes"], 65536);
            assert_ne!(old["peerRef"], new["peerRef"]);
        }
    }
    for bad in [
        json!(0),
        json!(65535),
        json!(65537),
        Value::Null,
        json!(true),
        json!("65536"),
    ] {
        let mut p = preset();
        p["captureBytes"] = bad;
        let _hold = Catalog::use_config(json!([p]));
        assert!(pty_catalog::projection().is_empty());
    }
    let f = Fixture::new(false);
    let view = f.inspect();
    assert!(call(&f, open(&view, "")).is_err());
    assert!(f.session.panel.lock().unwrap().screen.captured().is_none());
}

#[test]
fn r831_capture_can_page_back_before_the_tail_without_releasing_or_refreshing_input() {
    let f = session();
    let message = format!(" early\n{} latest", "公开行\n".repeat(2000));
    feed(&f, &message);
    let view = f.inspect();
    assert!(view["text"].as_str().unwrap().ends_with(" latest"));
    assert!(!view["text"].as_str().unwrap().contains("early"));
    let op = open(&view, "");
    let mut page = call(&f, op.clone()).unwrap();
    assert_eq!(page["source"], view["review"]);
    assert_eq!(page["expiresAtMs"], view["expiresAtMs"]);
    assert_eq!(page["retainedBytes"], 5 + message.len());
    assert_eq!(page["truncated"], false);
    assert_eq!(page["page"], page["pages"]);
    assert!(page["pages"].as_u64().unwrap() >= 5);
    assert!(page.get("prompt").is_none());
    assert!(page.get("review").is_none());
    assert!(call(&f, op).is_err());
    assert!(f.call("main", decide(&view, "send")).is_err());
    let mut chunks = vec![];
    loop {
        let text = page["text"].as_str().unwrap();
        assert!(text.len() <= 4096);
        chunks.push(text.to_owned());
        if page["page"] == 1 {
            break;
        }
        let move_back = step(&page, "older");
        let next = call(&f, move_back.clone()).unwrap();
        assert_eq!(next["source"], page["cursor"]);
        assert_ne!(next["cursor"], page["cursor"]);
        assert_eq!(next["page"].as_u64().unwrap() + 1, page["page"]);
        assert_eq!(next["expiresAtMs"], view["expiresAtMs"]);
        assert!(call(&f, move_back).is_err());
        page = next;
    }
    chunks.reverse();
    assert_eq!(chunks.concat(), format!("ready{message}"));
    let second = call(&f, step(&page, "newer")).unwrap();
    assert_eq!(second["page"], 2);
    assert_eq!(second["text"], chunks[1]);
    assert!(f.memory.writes.lock().unwrap().is_empty());
    let end = step(&second, "close");
    assert_eq!(call(&f, end.clone()).unwrap()["status"], "closed");
    assert!(call(&f, end).is_err());
    assert!(call(&f, step(&second, "newer")).is_err());
    assert_eq!(
        f.call("main", decide(&f.inspect(), "send")).unwrap()["status"],
        "written"
    );
}

#[test]
fn r831_literal_search_keeps_utf8_matches_intact_across_pages_and_discards_controls() {
    let f = session();
    let term = "中.文";
    feed(
        &f,
        &format!(
            "{}{}{}{}\x1b]52;{}\x07",
            " ".repeat(4089),
            term,
            " abc\n".repeat(1800),
            term,
            term
        ),
    );
    let view = f.inspect();
    let last = call(&f, open(&view, term)).unwrap();
    assert_eq!(last["pages"], 2);
    assert_eq!(last["matches"], 2);
    assert_eq!(last["pageMatches"], 1);
    assert!(last["text"].as_str().unwrap().ends_with(term));
    let prev = call(&f, step(&last, "older")).unwrap();
    assert_eq!(prev["startByte"], 4094);
    assert!(prev["text"].as_str().unwrap().starts_with(term));
    assert_eq!(prev["pageMatches"], 1);
    let empty = call(&f, open(&f.inspect(), "中.*文")).unwrap();
    assert_eq!(empty["page"], 0);
    assert_eq!(empty["pages"], 0);
    assert_eq!(empty["matches"], 0);
    assert_eq!(empty["text"], "");
    assert!(call(&f, step(&prev, "newer")).is_err());
    assert!(f.memory.writes.lock().unwrap().is_empty());
}

#[test]
fn r831_capture_is_bounded_in_memory_and_invalid_data_destroys_the_extended_buffer() {
    let mut screen = screen::Screen::for_session(true);
    for _ in 0..8 {
        screen.push("老字行\n".repeat(1600).as_bytes()).unwrap();
    }
    let (text, discarded) = screen.captured().unwrap();
    assert!(discarded);
    assert!((65534..=65536).contains(&text.len()));
    assert!(text.ends_with("老字行\n"));
    screen.push(&[0xf0, 0x9f]).unwrap();
    assert!(screen.captured().is_none());
    screen.push(&[0x8c, 0x8d]).unwrap();
    assert!(screen.captured().unwrap().0.ends_with('🌍'));
    screen.push(&[0x80]).unwrap();
    assert!(screen.captured().is_none());
    let mut screen = screen::Screen::for_session(true);
    screen.push(b"first\npass").unwrap();
    assert!(screen.push(b"word=sample").is_err());
    assert!(screen.captured().is_none());
    assert!(screen.text().is_empty());
    assert!(screen.blocked);
}

#[test]
fn r831_invalid_searches_crossed_requests_and_foreign_windows_cannot_access_a_capture() {
    let f = session();
    let view = f.inspect();
    for term in [
        " ",
        "\t",
        "\u{202e}",
        "secret\n",
        "password=",
        &"文".repeat(43),
    ] {
        assert!(call(&f, open(&view, term)).is_err());
    }
    let op = open(&view, "ready");
    let original = request(&f, op.clone());
    for name in ["answer", "propose"] {
        let mut mixed = original.clone();
        mixed[name] = if name == "answer" {
            decide(&view, "send")
        } else {
            json!({"review":view["review"],"prompt":"line"})
        };
        assert!(
            execute(
                &f.owner,
                "main",
                f.session.vault,
                serde_json::from_value(mixed).unwrap()
            )
            .is_err()
        );
    }
    assert!(serde_json::from_value::<Request>(request(&f, Value::Null)).is_err());
    let mut extra = original.clone();
    extra["capture"]["command"] = json!("invalid");
    assert!(serde_json::from_value::<Request>(extra).is_err());
    for name in ["generation", "taskId", "dispatchId"] {
        let mut wrong = original.clone();
        wrong[name] = json!("other");
        assert!(
            execute(
                &f.owner,
                "main",
                f.session.vault,
                serde_json::from_value(wrong).unwrap()
            )
            .is_err()
        );
    }
    assert!(
        execute(
            &f.owner,
            "detached",
            f.session.vault,
            serde_json::from_value(original).unwrap()
        )
        .is_err()
    );
    let page = call(&f, op).unwrap();
    assert_eq!(page["matches"], 1);
    assert!(f.memory.writes.lock().unwrap().is_empty());
}

#[test]
fn r831_late_bytes_vault_lease_and_replaced_presets_invalidate_the_entire_view() {
    for fault in ["output", "vault", "lease", "catalog", "refreshed", "exit"] {
        let f = session();
        feed(&f, &"normal text\n".repeat(400));
        let view = f.inspect();
        let page = call(&f, open(&view, "")).unwrap();
        match fault {
            "output" => feed(&f, "!"),
            "vault" => {
                f.owner.on_vault_locked(now_ms()).unwrap();
            }
            "lease" => {
                f.owner.leases.revoke_for_dispatch(&f.session.dispatch);
            }
            "catalog" => {
                pty_catalog::FIXTURE
                    .with(|v| v.replace(Some(json!([config("aider")]).to_string())));
            }
            "refreshed" => {
                f.inspect();
            }
            _ => f.exited(0),
        };
        assert!(call(&f, step(&page, "older")).is_err(), "{fault}");
        assert!(f.call("main", decide(&view, "send")).is_err(), "{fault}");
        assert!(f.memory.writes.lock().unwrap().is_empty());
    }
}

#[test]
fn r831_exit_capture_does_not_authorize_a_report_or_disclose_text_in_persistent_events() {
    let f = session();
    f.call("main", decide(&f.inspect(), "send")).unwrap();
    feed(&f, " uncovered alias");
    f.inspect();
    f.exited(0);
    let view = f.inspect();
    let page = call(&f, open(&view, "uncovered")).unwrap();
    assert_eq!(page["matches"], 1);
    assert!(f.call("main", decide(&view, "accept")).is_err());
    assert!(call(&f, step(&page, "close")).is_ok());
    let s = f.owner.store_guard().unwrap();
    let contains: bool = s
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM events WHERE projection_json LIKE '%uncovered%')
        OR EXISTS(SELECT 1 FROM settings WHERE value_json LIKE '%uncovered%')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!contains);
}
