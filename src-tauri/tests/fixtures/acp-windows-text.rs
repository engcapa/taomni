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
    assert!(receive("initialize", 1).contains(r#""protocolVersion":2"#));
    send(
        r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":2,"capabilities":{"session":{}},"info":{"name":"offline.qa","version":"1.0"}}}"#,
    );
    let opened = receive("session/new", 2);
    assert!(opened.contains("taomni-agent-") && opened.contains(r#""mcpServers":[]"#));
    send(r#"{"jsonrpc":"2.0","id":2,"result":{"sessionId":"root"}}"#);
    let prompt = receive("session/prompt", 3);
    let attached = prompt.contains(" attach-sample\"");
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
    let port: u16 = if attached {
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
        r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"root","update":{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}}}"#,
    );
    receive("session/close", 4);
    send(r#"{"jsonrpc":"2.0","id":4,"result":{}}"#);
}
