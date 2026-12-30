//! Disposable wasm32-unknown-unknown protocol peer. Hosted macOS only.
//! Import just the ABI used by this example instead of a native runtime.
#![no_main]

#[repr(C)]
struct Vector {
    data: *const u8,
    len: usize,
}

#[link(wasm_import_module = "wasi_snapshot_preview1")]
unsafe extern "C" {
    fn fd_read(fd: u32, vec: *const Vector, n: u32, done: *mut u32) -> u32;
    fn fd_write(fd: u32, vec: *const Vector, n: u32, done: *mut u32) -> u32;
    fn fd_fdstat_get(fd: u32, stat: *mut u8) -> u32;
    fn fd_prestat_get(fd: u32, stat: *mut u8) -> u32;
    fn environ_sizes_get(n: *mut u32, bytes: *mut u32) -> u32;
}

#[path = "acp-follow-series.rs"]
mod series;

fn receive(method: &str) -> String {
    let mut bytes = Vec::new();
    loop {
        let mut byte = 0u8;
        let mut n = 0;
        let v = Vector {
            data: &raw mut byte,
            len: 1,
        };
        // SAFETY: The memory is live through the synchronous call.
        assert_eq!(unsafe { fd_read(0, &v, 1, &mut n) }, 0);
        assert_eq!(n, 1);
        if byte == b'\n' {
            break;
        }
        assert!(bytes.len() < 32768);
        bytes.push(byte);
    }
    let line = String::from_utf8(bytes).unwrap();
    assert!(line.contains(method));
    assert!(!line.contains("private-qa-profile") && !line.contains("TAOMNI_"));
    line
}

fn send(data: &str) {
    let mut n = 0;
    let v = Vector {
        data: data.as_ptr(),
        len: data.len(),
    };
    // SAFETY: The string and byte count are in current linear memory.
    assert_eq!(unsafe { fd_write(1, &v, 1, &mut n) }, 0);
    assert_eq!(n as usize, data.len());
}

fn verify_absent() {
    let mut stat = [0u8; 24];
    let mut n = 0;
    let v = Vector {
        data: stat.as_mut_ptr(),
        len: 1,
    };
    // SAFETY: both return buffers remain in guest memory.
    unsafe {
        assert_eq!(fd_fdstat_get(3, stat.as_mut_ptr()), 8);
        assert_eq!(fd_read(3, &v, 1, &mut n), 8);
    }
}

fn workspace(prompt: &str) {
    assert!(prompt.contains(r#"\"untrustedReadOnlyWorkspace\""#));
    assert!(prompt.contains(r#"\"descriptor\":3"#) && prompt.contains(r#"\"count\":2"#));
    for hidden in [
        "reviewed-workspace.json",
        "second-source-qa",
        "public QA",
        "pub const",
        "worktree:read",
    ] {
        assert!(!prompt.contains(hidden));
    }
    let mut stat = [0u8; 24];
    let mut chunk = [0u8; 7];
    let mut data = Vec::new();
    let v = Vector {
        data: chunk.as_mut_ptr(),
        len: chunk.len(),
    };
    let mut n = 0;
    // SAFETY: validated descriptor functions can write only into the live
    // stat and read buffers supplied in current linear memory.
    unsafe {
        assert_eq!(fd_prestat_get(3, stat.as_mut_ptr()), 8);
        assert_eq!(fd_fdstat_get(3, stat.as_mut_ptr()), 0);
        assert_eq!(stat[0], 4);
        assert_eq!(&stat[8..16], &2u64.to_le_bytes());
        assert_eq!(&stat[16..24], &[0; 8]);
        assert_eq!(fd_write(3, &v, 1, &mut n), 8);
        loop {
            assert_eq!(fd_read(3, &v, 1, &mut n), 0);
            if n == 0 {
                break;
            }
            assert!(data.len() < 4096);
            data.extend_from_slice(&chunk[..n as usize]);
        }
        assert_eq!(fd_read(3, &v, 1, &mut n), 0);
        assert_eq!(n, 0);
    }
    let expected = r#"{"version":1,"entries":[{"ordinal":1,"text":"public QA text 文字"},{"ordinal":2,"text":"pub const QA: i32 = 7;"}]}"#;
    assert_eq!(data, expected.as_bytes());
}

#[unsafe(no_mangle)]
pub extern "C" fn _start() {
    let (mut count, mut size) = (1, 1);
    let mut stat = [0u8; 32];
    // SAFETY: valid return buffers, no shared pointers.
    unsafe {
        assert_eq!(environ_sizes_get(&mut count, &mut size), 0);
        assert_eq!((count, size), (0, 0));
        assert_eq!(fd_prestat_get(3, stat.as_mut_ptr()), 8);
    }
    verify_absent();
    assert!(receive("initialize").contains(r#""protocolVersion":2"#));
    send(
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":2,"capabilities":{"session":{}},"info":{"name":"wasi.qa","version":"1.0"}}}
"#,
    );
    let opened = receive("session/new");
    assert!(opened.contains(r#""cwd":"/""#) && opened.contains(r#""mcpServers":[]"#));
    send(
        r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"root"}}
"#,
    );
    verify_absent();
    let prompt = receive("session/prompt");
    let reviewed = prompt.contains(" attach-workspace\"");
    if reviewed {
        workspace(&prompt);
    } else {
        verify_absent();
    }
    let attached = prompt.contains(" attach-sample\"");
    assert!(!prompt.contains("chosen-source-qa") && !prompt.contains("review-only-qa"));
    assert_eq!(
        prompt.matches("untrustedPublicText").count(),
        usize::from(attached)
    );
    if attached {
        assert!(prompt.contains(r#"{\"untrustedPublicText\":\"public QA text 文字\"}"#));
    }
    let context = prompt.contains(" context-follow ");
    let follow = context || prompt.contains(" public-follow\"");
    let additional = prompt.contains(" turn-file context-follow ");
    assert!(prompt.contains(if additional && reviewed {
        r#""text":"approved example turn-file context-follow attach-workspace""#
    } else if additional && attached {
        r#""text":"approved example turn-file context-follow attach-sample""#
    } else if context && reviewed {
        r#""text":"approved example context-follow attach-workspace""#
    } else if context && attached {
        r#""text":"approved example context-follow attach-sample""#
    } else if follow {
        r#""text":"approved example public-follow""#
    } else if reviewed {
        r#""text":"approved example attach-workspace""#
    } else if attached {
        r#""text":"approved example attach-sample""#
    } else {
        r#""text":"approved example""#
    }));
    send(
        r#"{"jsonrpc":"2.0","id":"tool","method":"session/request_permission","params":{"sessionId":"root","options":[]}}
"#,
    );
    assert!(receive("tool").contains(r#""code":-32601"#));
    verify_absent();
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"user_message","messageId":"one"}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"running","background":[]}}}
{"jsonrpc":"2.0","id":3,"result":{"messageId":"one"}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"type":"text","text":"removed content"}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_thought_chunk","messageId":"a","content":{"type":"text","text":"hidden thought"}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message","messageId":"a","content":[{"type":"text","text":"offline reviewed"}]}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"b","content":{"type":"text","text":"second line"}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"type":"text","text":" answer"}}}}
{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}}}
"#,
    );
    if follow {
        let next = receive("session/prompt");
        assert!(next.contains(r#""id":4"#));
        assert_eq!(
            next.matches(r#""text":"#).count(),
            if additional { 2 } else { 1 }
        );
        for hidden in [
            "releaseAuthorized",
            "review-only-qa",
            "public QA text",
            "changed after first release",
            "pub const QA",
            "chosen-source-qa",
            "reviewed-workspace.json",
            "descriptor",
            "private unselected text",
        ] {
            assert!(!next.contains(hidden));
        }
        assert!(next.contains(r#""sessionId":"root""#));
        assert!(next.contains(r#""text":"Now compare the headings""#));
        assert!(
            !next.contains("RESUME:")
                && !next.contains("ANSWER:")
                && !next.contains("offline reviewed")
        );
        assert!(!next.contains("untrustedReadOnlyWorkspace"));
        assert!(!next.contains("approved-later-qa") && !next.contains("turn-file"));
        if additional {
            assert_eq!(next.matches("untrustedPublicText").count(), 1);
            assert!(next.contains(r#"{\"untrustedPublicText\":\"Fresh public excerpt 第二轮\"}"#));
            for hidden in [
                "lease-",
                "digest",
                "release",
                "sha256",
                "bytes",
                "relative",
                "review",
                "approved-later-qa",
            ] {
                assert!(!next.contains(hidden));
            }
        } else {
            assert!(!next.contains("untrustedPublicText"));
            assert!(!next.contains("Fresh public excerpt"));
        }
        verify_absent();
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"user_message","messageId":"two"}}}
"#,
        );
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"running","background":[]}}}
"#,
        );
        send(
            r#"{"jsonrpc":"2.0","id":4,"result":{"messageId":"two"}}
"#,
        );
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message","messageId":"c","content":[{"type":"text","text":"Only the new answer"}]}}}
"#,
        );
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}}}
"#,
        );
        if additional {
            series::complete(
                reviewed,
                |method, _| {
                    verify_absent();
                    receive(method)
                },
                |line| send(&format!("{line}\n")),
            );
            return;
        }
        receive("session/close");
        send(
            r#"{"jsonrpc":"2.0","id":5,"result":{}}
"#,
        );
        return;
    }
    receive("session/close");
    send(
        r#"{"jsonrpc":"2.0","id":4,"result":{}}
"#,
    );
}
