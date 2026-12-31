use super::*;
use screen::Screen;

fn note(phase: &str, ordinal: u64) -> Value {
    json!({"phase":phase,"ordinal":ordinal})
}

#[test]
fn r1471_only_complete_osc_133_markers_survive_all_utf8_and_terminator_splits() {
    for (body, phase) in [
        ("A", "promptStart"),
        ("B", "commandStart"),
        ("C", "outputStart"),
        ("D", "commandEnd"),
        ("D;0", "commandEnd"),
        ("D;255", "commandEnd"),
    ] {
        for (opening, closing) in [("\x1b]", "\x07"), ("\x1b]", "\x1b\\"), ("\u{9d}", "\u{9c}")] {
            let data = format!("好{opening}133;{body}{closing}!");
            for split in 0..=data.len() {
                let mut screen = Screen::for_session(true);
                screen.push(&data.as_bytes()[..split]).unwrap();
                if split < data.len() - 1 {
                    assert!(screen.shell_hint.is_none());
                    assert_eq!(screen.hints, 0);
                }
                screen.push(&data.as_bytes()[split..]).unwrap();
                assert_eq!(json!(screen.shell_hint), note(phase, 1));
                assert_eq!(screen.text(), "好!");
                assert_eq!(screen.captured(), Some(("好!", false)));
                assert_eq!(json!(screen.display.snapshot())["rows"][0], "好!");
                assert_eq!(screen.hints, 1);
            }
        }
    }
}

#[test]
fn r1471_clipboard_titles_near_matches_and_other_strings_never_become_hints_or_text() {
    let mut screen = Screen::for_session(true);
    screen.push(b"Visible\x1b]133;C\x07").unwrap();
    let invalid = [
        "133;D;256",
        "133;D;-1",
        "133;D;00",
        "133;D;01",
        "133;D;1;private",
        "133;D;",
        "133;A;private",
        "133;B ",
        "133;C\x1b",
        "133;D\x1b\x1b",
        "133;\x1bA",
        "133;D;９",
        "133;D;4294967296",
        "133;D;000",
        "133;D;1\n",
        "52;133;A",
        "0;secret",
        "1337;A",
    ];
    for body in invalid {
        let raw = format!("\x1b]{body}\x07");
        for byte in raw.as_bytes() {
            screen.push(&[*byte]).unwrap();
        }
    }
    screen
        .push(b"\x1bP133;A\x1b\\\x1b]133;C\xff\x1b\\")
        .unwrap();
    assert_eq!(screen.hints, invalid.len() as u64 + 2);
    assert_eq!(json!(screen.shell_hint), note("outputStart", 1));
    assert_eq!(screen.text(), "Visible");
    assert!(screen.captured().is_none());
}

#[test]
fn r1471_malformed_oversized_control_does_not_pollute_the_next_completed_hint() {
    let mut screen = Screen::default();
    screen.push(b"ready\x1b]133;D;").unwrap();
    for _ in 0..3 {
        screen.push(&[b'8'; 8192]).unwrap();
    }
    assert!(!screen.readable());
    screen.push(b"\x1b\\\x1b]133;B\x1b").unwrap();
    assert_eq!(screen.hints, 1);
    assert!(screen.shell_hint.is_none());
    assert!(!screen.readable());
    screen.push(b"\\").unwrap();
    assert_eq!(json!(screen.shell_hint), note("commandStart", 2));
    assert!(screen.readable());
    screen.clear();
    assert!(screen.shell_hint.is_none());
    assert!(!screen.readable());
}

#[test]
fn r1471_control_only_output_does_not_invite_input_or_satisfy_a_follow_up() {
    let mut screen = Screen::for_session(true);
    screen.push(b"\x1b]133;B\x07").unwrap();
    assert!(!screen.readable());
    assert!(screen.captured().is_none());
    screen.push(b"ready").unwrap();
    let anchor = screen.anchor("hello");
    screen
        .push(b"\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;B\x07")
        .unwrap();
    assert!(!screen.changed_since(&anchor));
    assert_eq!(json!(screen.shell_hint), note("commandStart", 4));
    assert_eq!(screen.captured(), Some(("ready", false)));
}

#[test]
fn r1471_status_is_not_an_exit_receipt_and_never_overrides_a_real_nonzero_exit() {
    let f = Fixture::new(false);
    let first = f.inspect();
    assert_eq!(first["shellHint"], note("promptStart", 1));
    f.call("main", decide(&first, "send")).unwrap();
    f.memory
        .output
        .lock()
        .unwrap()
        .extend_from_slice(b"\x1b]133;D;0\x07\x1b]52;private\x07");
    let view = f.inspect();
    assert_eq!(view["shellHint"], note("commandEnd", 2));
    assert_eq!(view["hints"], 3);
    assert_eq!(view["status"], "written");
    assert!(view["exitCode"].is_null());
    assert_eq!(view["canPropose"], false);
    assert_eq!(view["canAccept"], false);
    assert!(!view.to_string().contains("private"));
    assert!(f.call("main", decide(&view, "accept")).is_err());
    f.exited(7);
    let final_view = f.inspect();
    assert_eq!(final_view["exitCode"], 7);
    assert_eq!(final_view["canAccept"], false);
    assert_eq!(final_view["shellHint"], view["shellHint"]);
    assert!(f.call("main", decide(&final_view, "accept")).is_err());
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
}

#[test]
fn r1471_later_control_invalidates_an_old_human_review_even_with_identical_text() {
    let f = Fixture::new(false);
    let first = f.inspect();
    f.memory
        .output
        .lock()
        .unwrap()
        .extend_from_slice(b"\x1b]133;D;0\x07");
    assert!(f.call("main", decide(&first, "send")).is_err());
    assert!(f.memory.writes.lock().unwrap().is_empty());
    let next = f.inspect();
    assert_eq!(first["text"], next["text"]);
    assert_eq!(next["shellHint"], note("commandEnd", 2));
    assert_ne!(first["review"], next["review"]);
    f.call("main", decide(&next, "send")).unwrap();
    assert_eq!(f.memory.writes.lock().unwrap().len(), 1);
}

#[test]
fn r1471_null_line_count_is_not_the_digest_of_an_omitted_catalog_permission() {
    let legacy = config("aider");
    let _catalog = Catalog::use_config(json!([legacy]));
    assert_eq!(
        serde_json::to_value(pty_catalog::target(AGENT).unwrap()).unwrap(),
        legacy
    );
    for item in [Value::Null, json!(true), json!("1"), json!(1.5)] {
        let mut bad = legacy.clone();
        bad["maxInputs"] = item;
        let _invalid = Catalog::use_config(json!([bad]));
        assert!(pty_catalog::target(AGENT).is_err());
        assert!(pty_catalog::projection().is_empty());
    }
}
