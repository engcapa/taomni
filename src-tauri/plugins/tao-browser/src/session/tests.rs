use super::*;

fn packet(kind: u8, sequence: u8, viewport: u8, frame: u8, data: &[u8]) -> Vec<u8> {
    let mut event = vec![0; 28];
    event[0..4].copy_from_slice(&[b'T', b'B', 1, kind]);
    event[4] = sequence;
    event[8] = viewport;
    if kind == 1 {
        event[12] = 1;
        event[16] = 1;
    }
    event[20] = frame;
    event.extend_from_slice(data);
    event
}

#[test]
fn stale_paints_need_exact_ack_even_after_hiding() {
    let mut page = packets::Packets::default();
    let show =
        br#"{"kind":"visibility","sequence":1,"viewport":1,"visible":true,"width":1,"height":1}"#;
    let hide =
        br#"{"kind":"visibility","sequence":2,"viewport":2,"visible":false,"width":1,"height":1}"#;
    assert!(page.command(hide, 2).is_err());
    page.command(show, 2).unwrap();
    assert!(page.command(show, 2).is_err());
    assert!(page.event(&packet(1, 1, 2, 1, &[0; 4])).is_err());
    assert!(page.event(&packet(1, 1, 1, 1, &[0; 3])).is_err());
    page.command(hide, 2).unwrap();
    page.event(&packet(1, 1, 1, 1, &[0; 4])).unwrap();
    assert!(page.event(&packet(1, 2, 1, 2, &[0; 4])).is_err());
    assert!(
        page.command(br#"{"kind":"ack","sequence":3,"viewport":2,"frame":2}"#, 2)
            .is_err()
    );
    page.command(br#"{"kind":"ack","sequence":3,"viewport":2,"frame":1}"#, 2)
        .unwrap();
    assert!(page.event(&packet(1, 2, 1, 1, &[0; 4])).is_err());
    assert!(page.event(&packet(1, 2, 2, 2, &[0; 4])).is_err());
}

#[test]
fn route_revision_and_origin_only_status_are_enforced_before_delivery() {
    let mut page = packets::Packets::default();
    let show =
        br#"{"kind":"visibility","sequence":1,"viewport":1,"visible":true,"width":1,"height":1}"#;
    page.command(show, 7).unwrap();
    let navigate = br#"{"kind":"navigate","sequence":2,"viewport":1,"address":"https://example.org/path","revision":7}"#;
    assert!(page.command(navigate, 8).is_err());
    page.command(navigate, 7).unwrap();
    for origin in [
        "file:///secret",
        "https://user@example.org",
        "https://example.org/path",
        "https://example.org/?a=1",
        "https://example.org/#hidden",
    ] {
        assert!(page.event(&packet(2, 1, 1, 0, origin.as_bytes())).is_err());
    }
    page.event(&packet(2, 1, 1, 0, b"https://example.org/"))
        .unwrap();
    page.event(&packet(3, 2, 1, 0, &[])).unwrap();
    assert!(page.event(&packet(2, 3, 1, 0, &[])).is_err());
}

pub(super) fn owner() -> Owner {
    Owner {
        host: Uuid::new_v4(),
        generation: Uuid::new_v4(),
        window: Uuid::new_v4(),
        surface: Uuid::new_v4(),
        identity: Uuid::new_v4(),
        route_revision: 6,
    }
}

fn reply(id: u32, bytes: &[u8]) -> io::Result<Vec<u8>> {
    Ok([id.to_le_bytes().as_slice(), bytes].concat())
}

fn paired(principal: &Owner, now: Instant) -> Session<Vec<u8>> {
    let mut session = Session::start(vec![], principal.clone(), now).unwrap();
    let bytes = std::mem::take(&mut session.writer);
    assert_eq!(bytes.len(), 25);
    assert_eq!(&bytes[..9], &[21, 0, 0, 0, 0, 0, 0, 0, b'H']);
    let hello = Session::<Vec<u8>>::read(&mut bytes.as_slice());
    assert_eq!(session.accept(hello, now).unwrap(), Event::Paired);
    session
}

#[test]
fn navigation_outcomes_reach_only_the_bound_surface_and_never_carry_text() {
    let now = Instant::now();
    let a = owner();
    for (kind, category, data) in [(5, 4, &[][..]), (5, 1, &b"url"[..]), (6, 0, &[][..])] {
        let mut session = paired(&a, now);
        session.open(a.clone(), now).unwrap();
        session.accept(reply(1, b"open"), now).unwrap();
        for (seq, value) in [1, 2, 3, 0].into_iter().enumerate() {
            let mut outcome = packet(5, seq as u8 + 1, 0, 0, &[]);
            outcome[12] = value;
            assert_eq!(
                session.accept(reply(1, &outcome), now).unwrap(),
                Event::Page(a.clone(), outcome)
            );
        }
        let mut bad = packet(kind, 5, 0, 0, data);
        bad[12] = category;
        assert!(session.accept(reply(1, &bad), now).is_err());
        assert!(session.bindings.is_empty());
    }
}

#[test]
fn a_lost_renderer_drains_only_its_validated_commands_and_never_rebinds() {
    let now = Instant::now();
    let first = owner();
    let second = Owner {
        surface: Uuid::new_v4(),
        ..first.clone()
    };
    let mut session = paired(&first, now);
    for (handle, page) in [(1, &first), (2, &second)] {
        session.open(page.clone(), now).unwrap();
        session.accept(reply(handle, b"open"), now).unwrap();
    }
    let show =
        br#"{"kind":"visibility","visible":true,"width":5,"height":8,"sequence":1,"viewport":1}"#;
    let click = br#"{"kind":"command","action":"back","sequence":2,"viewport":1}"#;
    session.send(&first, show, now).unwrap();
    session.send(&first, click, now).unwrap();
    assert!(session.send(&first, b"T\x02\0\0\0", now).is_err());
    session.writer.clear();
    let crash = packet(12, 1, 1, 0, &[]);
    assert_eq!(
        session.accept(reply(1, &crash), now).unwrap(),
        Event::Page(first.clone(), crash)
    );
    assert_eq!(session.writer, [9, 0, 0, 0, 1, 0, 0, 0, b'T', 2, 0, 0, 0]);
    assert!(
        session
            .send(
                &first,
                br#"{"kind":"close","viewport":1,"sequence":3,"force":true}"#,
                now
            )
            .is_err()
    );
    assert_eq!(
        session.accept(reply(1, b"end"), now).unwrap(),
        Event::Disconnected(first.clone())
    );
    session.send(&second, show, now).unwrap();
    session.send(&second, click, now).unwrap();
    session.open(first, now).unwrap();
    assert_eq!(session.last, 3);
    assert!(
        session
            .accept(reply(1, &packet(12, 2, 1, 0, &[])), now)
            .is_err()
    );
    assert!(session.bindings.is_empty());
}

#[test]
fn malformed_renderer_loss_receipts_still_revoke_the_session() {
    let now = Instant::now();
    let a = owner();
    for payload in [
        packet(12, 2, 0, 0, &[]),
        packet(12, 1, 0, 1, &[]),
        packet(12, 1, 0, 0, b"details"),
    ] {
        let mut session = paired(&a, now);
        session.open(a.clone(), now).unwrap();
        session.accept(reply(1, b"open"), now).unwrap();
        session.writer.clear();
        assert!(session.accept(reply(1, &payload), now).is_err());
        assert!(session.writer.is_empty());
        assert!(session.bindings.is_empty());
    }
}

#[test]
fn handles_are_native_monotone_and_owned_by_exact_surface() {
    let now = Instant::now();
    let a = owner();
    let mut b = a.clone();
    b.surface = Uuid::new_v4();
    let mut session = paired(&a, now);
    session.open(a.clone(), now).unwrap();
    assert_eq!(session.writer, [9, 0, 0, 0, 0, 0, 0, 0, b'O', 1, 0, 0, 0]);
    assert!(session.send(&a, b"premature", now).is_err());
    assert!(session.open(a.clone(), now).is_err());
    assert!(session.open(owner(), now).is_err());
    assert_eq!(
        session.accept(reply(1, b"open"), now).unwrap(),
        Event::Opened(a.clone())
    );
    session.open(b.clone(), now).unwrap();
    assert_eq!(
        session.accept(reply(2, b"open"), now).unwrap(),
        Event::Opened(b.clone())
    );
    let mut stale = b.clone();
    stale.route_revision += 1;
    assert!(session.send(&stale, b"test", now).is_err());
    session.writer.clear();
    assert!(session.send(&b, b"Q", now).is_err());
    let close = br#"{"sequence":1,"viewport":0,"kind":"close","force":false}"#;
    session.send(&b, close, now).unwrap();
    assert_eq!(session.writer[4..8], 2_u32.to_le_bytes());
    assert_eq!(&session.writer[8..], close);
    let mut event = vec![0; 28];
    event[..4].copy_from_slice(b"TB\x01\x03");
    event[4] = 1;
    assert_eq!(
        session.accept(reply(1, &event), now).unwrap(),
        Event::Page(a.clone(), event)
    );
    assert_eq!(
        session.accept(reply(1, b"end"), now).unwrap(),
        Event::Disconnected(a.clone())
    );
    assert!(session.send(&a, b"stale", now).is_err());
    session.open(a, now).unwrap();
    assert_eq!(session.last, 3);
    assert!(session.accept(reply(1, b"open"), now).is_err());
    assert!(session.bindings.is_empty());
}

#[test]
fn handshake_truncation_timeout_and_shutdown_are_terminal() {
    let now = Instant::now();
    let a = owner();
    let mut missing = a.clone();
    missing.host = Uuid::nil();
    assert!(Session::start(vec![], missing, now).is_err());
    let mut missing = a.clone();
    missing.generation = Uuid::nil();
    assert!(Session::start(vec![], missing, now).is_err());
    let mut bad = Session::start(vec![], a.clone(), now).unwrap();
    assert!(bad.accept(reply(0, b"H"), now).is_err());
    assert!(bad.open(a.clone(), now).is_err());
    for size in [0, 4, 5, u32::MAX] {
        let mut session = paired(&a, now);
        let input = Session::<Vec<u8>>::read(&mut size.to_le_bytes().as_slice());
        assert!(session.accept(input, now).is_err());
        assert!(session.heartbeat(now).is_err());
    }
    let mut session = paired(&a, now);
    session.heartbeat(now).unwrap();
    assert!(session.heartbeat(now).is_err());
    let later = now + Duration::from_secs(3);
    assert_eq!(
        session.accept(reply(0, b"P"), later).unwrap(),
        Event::Heartbeat
    );
    assert!(session.check_deadline(now + TIMEOUT).is_ok());
    assert!(session.check_deadline(later + TIMEOUT).is_err());
    let mut session = paired(&a, now);
    session.stop(now).unwrap();
    assert!(session.open(a, now).is_err());
    assert_eq!(
        session.accept(reply(0, b"Q"), now).unwrap(),
        Event::Shutdown
    );
    assert!(session.heartbeat(now).is_err());
}

#[test]
fn validate_input_before_advancing_the_shared_pipe() {
    use serde_json::{Value, json};
    let mut page = packets::Packets::default();
    let mut sequence = 1;
    let mut send = |mut data: Value, viewport: u32, ok: bool| {
        data["sequence"] = json!(sequence);
        data["viewport"] = json!(viewport);
        let bytes = serde_json::to_vec(&data).unwrap();
        assert_eq!(page.command(&bytes, 2).is_ok(), ok, "sequence {sequence}");
        if ok {
            sequence += 1;
        }
    };
    let show = json!({"kind":"visibility","visible":true,"width":20,"height":15});
    let focus = json!({"kind":"focus","focused":true});
    let key = json!({"kind":"key","keyCode":13,"code":"Enter","modifiers":1,"down":true});
    let compose = json!({"kind":"ime","text":"组合","commit":false});
    send(show.clone(), 1, true);
    send(key.clone(), 1, false);
    send(compose.clone(), 1, false);
    send(focus.clone(), 1, true);
    for (field, value) in [
        ("keyCode", 0),
        ("keyCode", 256),
        ("modifiers", 16),
        ("down", 1),
        ("extra", 0),
    ] {
        let mut bad = key.clone();
        bad[field] = json!(value);
        send(bad, 1, false);
    }
    send(key.clone(), 1, true);
    send(
        json!({"kind":"ime","text":"😀".repeat(4097),"commit":true}),
        1,
        false,
    );
    send(compose.clone(), 1, true);
    send(
        json!({"kind":"ime","text":"😀".repeat(4096),"commit":true}),
        1,
        true,
    );
    send(json!({"kind":"focus","focused":false}), 1, true);
    send(key.clone(), 1, false);
    send(focus, 1, true);
    send(
        json!({"kind":"visibility","visible":false,"width":1,"height":1}),
        2,
        true,
    );
    send(show, 3, true);
    send(key, 3, false);
    send(compose, 3, false);
    for (x, y, button, ok) in [
        (20, 0, 0, false),
        (0, 15, 0, false),
        (1, 1, 3, false),
        (19, 14, 2, true),
    ] {
        send(
            json!({"kind":"pointer","x":x,"y":y,"action":"down","button":button}),
            3,
            ok,
        );
    }
    for (dx, dy, ok) in [
        (i32::MIN, 0, false),
        (0, 65537, false),
        (-65536, 65536, true),
    ] {
        send(json!({"kind":"wheel","x":1,"y":1,"dx":dx,"dy":dy}), 3, ok);
    }
    send(
        json!({"kind":"command","action":"find","text":"😀".repeat(513)}),
        3,
        false,
    );
    send(
        json!({"kind":"command","action":"find","text":""}),
        3,
        false,
    );
    send(
        json!({"kind":"command","action":"find","text":"中文"}),
        3,
        true,
    );
    for (action, count, button, buttons, modifiers, ok) in [
        ("down", 2, 0, 1, 2, true),
        ("up", 3, 2, 0, 8, true),
        ("move", 0, 0, 7, 15, true),
        ("down", 0, 0, 1, 1, false),
        ("down", 4, 0, 1, 1, false),
        ("move", 1, 1, 2, 8, false),
        ("up", 1, 1, 8, 0, false),
        ("up", 1, 1, 0, 16, false),
    ] {
        send(
            json!({"kind":"pointer","x":3,"y":2,"action":action,"button":button,
                   "buttons":buttons,"modifiers":modifiers,"clicks":count}),
            3,
            ok,
        );
    }
    send(
        json!({"kind":"menuAction","document":1,"token":1,"action":"paste"}),
        3,
        false,
    );
    send(json!({"kind":"command","action":"endFind"}), 3, true);
    send(json!({"kind":"command","action":"unknown"}), 3, false);
    send(json!({"kind":"command","action":"reload"}), 3, true);
}

#[test]
fn a_webview_cannot_issue_private_download_controls_or_choose_another_surface() {
    let now = Instant::now();
    let owner = owner();
    let mut session = paired(&owner, now);
    session.open(owner.clone(), now).unwrap();
    let command = b"DC\x01\0\0\0";
    assert!(session.transfer(&owner, command, now).is_err());
    session.accept(reply(1, b"open"), now).unwrap();
    session.writer.clear();
    assert!(session.send(&owner, command, now).is_err());
    let mut wrong = owner.clone();
    wrong.window = Uuid::new_v4();
    assert!(session.transfer(&wrong, command, now).is_err());
    assert!(session.writer.is_empty());
    session.transfer(&owner, command, now).unwrap();
    assert_eq!(&session.writer[8..], command);
    assert_eq!(
        session.accept(reply(1, b"D{}"), now).unwrap(),
        Event::Transfer(owner, b"{}".to_vec())
    );
    assert!(session.accept(reply(2, b"D{}"), now).is_err());
    assert!(session.bindings.is_empty());
}

fn visible_tool_session() -> (Session<Vec<u8>>, Owner, Instant) {
    let now = Instant::now();
    let owner = owner();
    let mut session = paired(&owner, now);
    session.open(owner.clone(), now).unwrap();
    session.accept(reply(1, b"open"), now).unwrap();
    session.send(&owner,
        br#"{"kind":"visibility","sequence":1,"viewport":1,"visible":true,"width":5,"height":8}"#, now).unwrap();
    let mut ready = packet(6, 1, 1, 1, &[]);
    ready[12] = 1;
    ready[16] = 1;
    session.accept(reply(1, &ready), now).unwrap();
    session.send(&owner,
        br#"{"kind":"pageTool","action":"showDevTools","sequence":2,"viewport":1,"request":1,"document":1}"#, now).unwrap();
    (session, owner, now)
}

#[test]
fn debugger_window_is_bound_to_one_open_and_never_forwarded_to_the_webview() {
    for stale in [false, true] {
        let (mut session, owner, now) = visible_tool_session();
        let mut open = packet(7, 2, 1, 1, &42_u64.to_le_bytes());
        open[12] = 2;
        open[16] = 1;
        assert_eq!(
            session.accept(reply(1, &open), now).unwrap(),
            Event::Page(owner.clone(), open[..28].to_vec())
        );
        if stale {
            session.send(&owner,
                br#"{"kind":"visibility","sequence":3,"viewport":2,"visible":false,"width":5,"height":8}"#, now).unwrap();
        }
        let stream = &mut session.bindings.get_mut(&1).unwrap().packets;
        assert_eq!(stream.take_tool_window(2, 1), None);
        assert_eq!(stream.take_tool_window(1, 2), None);
        assert_eq!(stream.take_tool_window(1, 1), (!stale).then_some(42));
        assert_eq!(stream.take_tool_window(1, 1), None);
    }
}

#[test]
fn debugger_window_rejects_malformed_or_unsolicited_handles() {
    for (state, request, target) in [
        (1, 1, 42u64),
        (4, 0, 42),
        (2, 2, 42),
        (2, 1, 0),
        (2, 1, u64::MAX),
    ] {
        let (mut session, _, now) = visible_tool_session();
        let mut open = packet(7, 2, 1, request, &target.to_le_bytes());
        open[12] = state;
        open[16] = 1;
        assert!(session.accept(reply(1, &open), now).is_err());
        assert!(session.bindings.is_empty());
    }
}
