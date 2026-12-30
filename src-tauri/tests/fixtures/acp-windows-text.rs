//! Hosted fixture only. Compile as an independent console executable.
//! Serve a single known transcript with no dependencies or shell.
use std::{
    env, fs,
    io::{self, Write},
    net::{Ipv4Addr, TcpStream},
    time::Duration,
};

fn read() -> String {
    let mut line = String::new();
    let n = io::stdin().read_line(&mut line).unwrap();
    assert!((1..=32768).contains(&n));
    assert!(line.contains(r#""jsonrpc":"2.0""#));
    assert!(!line.contains("private-qa-profile"));
    line
}
#[path = "acp-follow-series.rs"]
mod series;

fn receive(method: &str, id: u32) -> String {
    let line = read();
    assert!(line.contains(&format!(r#""method":"{method}""#)));
    assert!(line.contains(&format!(r#""id":{id}"#)));
    line
}
fn send(frame: &str) {
    println!("{}", frame);
    io::stdout().flush().unwrap();
}
const SNAPSHOT: &str = "reviewed-workspace.json";

#[cfg(windows)]
fn reviewed_workspace(prompt: &str) {
    use std::os::windows::fs::OpenOptionsExt;
    assert!(prompt.contains("untrustedReadOnlyWorkspace"));
    assert!(prompt.contains(SNAPSHOT));
    for hidden in [
        "second-source-qa",
        "public QA text",
        "pub const QA",
        "private unselected text",
    ] {
        assert!(!prompt.contains(hidden));
    }
    let bytes = fs::read_to_string(SNAPSHOT).unwrap();
    assert_eq!(
        bytes,
        r#"{"version":1,"entries":[{"ordinal":1,"text":"public QA text 文字"},{"ordinal":2,"text":"pub const QA: i32 = 7;"}]}"#
    );
    // FILE_EXECUTE, WRITE_DAC and WRITE_OWNER must be denied by the
    // actual package DACL, independently of the handle's sharing flags.
    for rights in [0x20, 0x40000, 0x80000] {
        let denied = fs::OpenOptions::new()
            .read(true)
            .access_mode(rights)
            .share_mode(7)
            .open(SNAPSHOT)
            .unwrap_err();
        assert_eq!(denied.raw_os_error(), Some(5));
    }
    assert!(fs::write(SNAPSHOT, "replace").is_err());
    assert!(fs::remove_file(SNAPSHOT).is_err());
    assert!(fs::rename(SNAPSHOT, "different.json").is_err());
    assert!(fs::read("unselected-source-qa.md").is_err());
    assert_eq!(fs::read_to_string(SNAPSHOT).unwrap(), bytes);
}

fn main() {
    assert_eq!(env::args().skip(1).collect::<Vec<_>>(), ["--acp"]);
    for key in [
        "TAOMNI_TASK_ID",
        "TAOMNI_CLI_BIN",
        "TAOMNI_PROFILE_DIR",
        "TAOMNI_LEASE_FILE",
        "TAOMNI_LPAC_PRIVATE_MARKER",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "GITHUB_ACTIONS",
    ] {
        assert!(env::var_os(key).is_none());
    }
    #[cfg(target_os = "linux")]
    {
        assert_eq!(env::current_dir().unwrap(), std::path::Path::new("/"));
        assert_eq!(env::var("HOME").as_deref(), Ok("/home/worker"));
        for key in env::vars_os().map(|(k, _)| k) {
            assert!(!key.to_string_lossy().starts_with("TAOMNI_"));
        }
        for path in [
            "/workspace",
            "/etc/hosts",
            "/etc/resolv.conf",
            "/usr/bin",
            "/bin",
            "/root",
            "/run/taomni/broker.sock",
        ] {
            assert!(fs::symlink_metadata(path).is_err(), "visible {path}");
        }
        assert_eq!(fs::read_dir("/home/worker").unwrap().count(), 0);
        assert!(fs::write("/home/worker/new", "no").is_err());
        assert!(fs::write("/run/taomni/provider", "no").is_err());
        let devices = fs::read_to_string("/proc/net/dev").unwrap();
        assert_eq!(
            devices
                .lines()
                .skip(2)
                .map(|l| l.split(':').next().unwrap().trim())
                .collect::<Vec<_>>(),
            ["lo"]
        );
    }
    #[cfg(windows)]
    {
        assert_eq!(
            fs::read("granted.sample").unwrap(),
            b"taomni-isolation-fixture-v1"
        );
        assert_eq!(
            fs::read("sealed.sample").unwrap_err().raw_os_error(),
            Some(5)
        );
        assert_eq!(
            fs::write("granted.sample", "changed")
                .unwrap_err()
                .raw_os_error(),
            Some(5)
        );
        assert_eq!(
            fs::write("new.txt", "changed").unwrap_err().raw_os_error(),
            Some(5)
        );
    }
    assert!(receive("initialize", 1).contains(r#""protocolVersion":2"#));
    send(
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":2,"capabilities":{"session":{}},"info":{"name":"offline.qa","version":"1.0"}}}"#,
    );
    let opened = receive("session/new", 2);
    assert!(fs::read(SNAPSHOT).is_err());
    #[cfg(target_os = "linux")]
    assert!(opened.contains(r#""cwd":"/""#) && opened.contains(r#""mcpServers":[]"#));
    #[cfg(windows)]
    assert!(opened.contains("taomni-agent-") && opened.contains(r#""mcpServers":[]"#));
    send(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"root"}}"#);
    let prompt = receive("session/prompt", 3);
    let attached = prompt.contains(" attach-sample\"");
    let workspace = prompt.contains(" attach-workspace\"");
    if workspace {
        #[cfg(target_os = "linux")]
        {
            assert!(fs::read(SNAPSHOT).is_err());
            assert_eq!(prompt.matches("untrustedPublicWorkspace").count(), 1);
            assert!(prompt.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"public QA text 文字\"},{\"ordinal\":2,\"text\":\"pub const QA: i32 = 7;\"}]}"#));
            for hidden in [
                "untrustedReadOnlyWorkspace",
                "reviewed-workspace.json",
                "second-source-qa",
                "unselected-source-qa",
                "private unselected text",
                "descriptor",
                "relative",
                "sha256",
                "lease-",
            ] {
                assert!(!prompt.contains(hidden));
            }
        }
        #[cfg(windows)]
        reviewed_workspace(&prompt);
    } else {
        assert!(!prompt.contains("untrustedReadOnlyWorkspace") && fs::read(SNAPSHOT).is_err());
        assert!(!prompt.contains("untrustedPublicWorkspace"));
    }
    assert!(!prompt.contains("chosen-source-qa") && !prompt.contains("review-only-qa"));
    assert_eq!(
        prompt.matches("untrustedPublicText").count(),
        usize::from(attached)
    );
    if attached {
        assert!(prompt.contains(r#"{\"untrustedPublicText\":\"public QA text 文字\"}"#));
    }
    let argument = prompt
        .split_once(r#""text":"loopback:"#)
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let additional = argument.contains(" turn-file context-follow ");
    let normalized = argument.replace(" turn-file context-follow ", " context-follow ");
    let argument = normalized.as_str();
    let context = argument.contains(" context-follow ");
    let follow = context || argument.ends_with(" public-follow");
    let port: u16 = if context {
        assert!(attached || workspace);
        argument
            .strip_suffix(if workspace {
                " context-follow attach-workspace"
            } else {
                " context-follow attach-sample"
            })
            .unwrap()
    } else if follow {
        argument.strip_suffix(" public-follow").unwrap()
    } else if workspace {
        argument.strip_suffix(" attach-workspace").unwrap()
    } else if attached {
        argument.strip_suffix(" attach-sample").unwrap()
    } else {
        argument
    }
    .parse()
    .unwrap();
    let denied = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, port).into(),
        Duration::from_millis(500),
    )
    .unwrap_err();
    #[cfg(target_os = "linux")]
    assert!(matches!(denied.raw_os_error(), Some(101 | 111 | 113)));
    #[cfg(windows)]
    assert_eq!(denied.raw_os_error(), Some(10013));
    send(
        r#"{"jsonrpc":"2.0","id":"tool","method":"session/request_permission","params":{"sessionId":"root","options":[]}}"#,
    );
    let denied = read();
    assert!(denied.contains(r#""id":"tool""#) && denied.contains(r#""code":-32601"#));
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"user_message","messageId":"one"}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"running","background":[]}}}"#,
    );
    send(r#"{"jsonrpc":"2.0","id":3,"result":{"messageId":"one"}}"#);
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"type":"text","text":"removed content"}}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_thought_chunk","messageId":"a","content":{"type":"text","text":"hidden thought"}}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message","messageId":"a","content":[{"type":"text","text":"offline reviewed"}]}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"b","content":{"type":"text","text":"second line"}}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message_chunk","messageId":"a","content":{"type":"text","text":" answer"}}}}"#,
    );
    send(
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}}}"#,
    );
    if follow {
        let next = receive("session/prompt", 4);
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
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"user_message","messageId":"two"}}}"#,
        );
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"running","background":[]}}}"#,
        );
        send(r#"{"jsonrpc":"2.0","id":4,"result":{"messageId":"two"}}"#);
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"agent_message","messageId":"c","content":[{"type":"text","text":"Only the new answer"}]}}}"#,
        );
        send(
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}}}"#,
        );
        if additional {
            series::complete(workspace, receive, send);
            return;
        }
        receive("session/close", 5);
        send(r#"{"jsonrpc":"2.0","id":5,"result":{}}"#);
        return;
    }
    receive("session/close", 4);
    send(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#);
}
