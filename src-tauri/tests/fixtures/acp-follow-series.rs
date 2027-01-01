//! The additional prompts run on the existing stdin/stdout pair. The
//! third question gets a fresh version. The fourth must receive no file.
//! Workspace-only sessions also get a separately reviewed group followed
//! by a question after local deletion. No paths or old bytes may reappear.
#[path = "acp-follow-csv.rs"]
mod csv;

pub(super) fn complete(
    workspace: bool,
    receive: impl Fn(&str, u32) -> String,
    send: impl Fn(&str),
) {
    let mut csv_order = None;
    for (id, user, agent, reply) in [
        (5, "three", "version3", "New version received"),
        (6, "four", "both4", "Kept both versions"),
        (7, "five", "group5", "Received the new group"),
        (8, "six", "all6", "Kept every version"),
        (9, "seven", "source7", "Received the approved sources"),
        (10, "eight", "retain8", "Retained the approved sources"),
    ] {
        if !workspace && id > 6 {
            break;
        }
        let input = receive("session/prompt", id);
        assert!(input.contains(&format!(r#""id":{id}"#)));
        assert!(input.contains(r#""sessionId":"root""#));
        if workspace && id == 7 {
            csv_order = csv::Order::identify(&input);
        }
        if let Some(order) = csv_order {
            let message = order
                .reply(id, &input)
                .expect("unexpected CSV workspace packet");
            respond(&send, id, user, agent, message);
            continue;
        }
        assert!(input.contains(r#""text":"Now compare the headings""#));
        assert_eq!(
            input.matches(r#""text":"#).count(),
            if matches!(id, 5 | 7 | 9) { 2 } else { 1 }
        );
        for hidden in [
            "Fresh public excerpt",
            "第二轮",
            "public QA text",
            "review-only-qa",
            "approved-later-qa",
            "public-group-qa",
            "private-name-qa",
            "other-name-qa",
            "first-metric-qa",
            "next-metric-qa",
            "first-stream-qa",
            "next-stream-qa",
            "Received approved JSON Lines files",
            "first-series-qa",
            "next-series-qa",
            "Received approved NDJSON files",
            "first-grid-qa",
            "next-grid-qa",
            "Received approved TSV files",
            "first-record-qa",
            "next-record-qa",
            "Received approved JSON records",
            "Received both approved tables",
            "Kept every version",
            "Received the approved sources",
            "Kept both versions",
            "Received the new group",
            "untrustedReadOnlyWorkspace",
            "lease-",
            "digest",
            "documents",
            "relative",
            "Only the new answer",
            "New version received",
            "offline reviewed",
            "private unselected",
            "changed after first release",
            "sha256",
            "release",
            "actorId",
            "approval",
        ] {
            assert!(!input.contains(hidden));
        }
        if id == 5 {
            assert_eq!(input.matches("untrustedPublicText").count(), 1);
            assert!(
                input.contains(r#"{\"untrustedPublicText\":\"New independent excerpt 第三轮\"}"#)
            );
        } else {
            assert!(
                !input.contains("untrustedPublicText")
                    && !input.contains("New independent excerpt")
            );
        }

        if id == 9 {
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r##"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"pub const SIZE: u32 = 23;\"},{\"ordinal\":2,\"text\":\"#define SIZE 23\"}]}"##));
        } else {
            assert!(!input.contains("pub const SIZE") && !input.contains("#define SIZE"));
        }
        if id != 7 && id != 9 {
            assert!(!input.contains("untrustedPublicWorkspace"));
        }
        let tables = input.contains("sample,value,ok") || input.contains("count,ratio");
        let records = input.contains("-17.0050") || input.contains("12.625");
        let tsv = input.contains("-73.0010") || input.contains("0.742");
        let jsonl = input.contains("-63.0010") || input.contains("0.642");
        let ndjson = input.contains("-53.0010") || input.contains("0.542");
        let reply = if ndjson {
            assert_eq!(id, 7);
            assert!(!jsonl && !tsv && !records && !tables);
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"{\\\"x\\\":-53.0010,\\\"ok\\\":true}\\r\\n{\\\"x\\\":2,\\\"ok\\\":false}\\r\\n\"},{\"ordinal\":2,\"text\":\"{\\\"ratio\\\":0.542,\\\"count\\\":5}\\n\"}]}"#));
            "Received approved NDJSON files"
        } else if jsonl {
            assert_eq!(id, 7);
            assert!(!tsv && !records && !tables);
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"{\\\"x\\\":-63.0010,\\\"ok\\\":true}\\r\\n{\\\"x\\\":2,\\\"ok\\\":false}\\r\\n\"},{\"ordinal\":2,\"text\":\"{\\\"ratio\\\":0.642,\\\"count\\\":5}\"}]}"#));
            "Received approved JSON Lines files"
        } else if tsv {
            assert_eq!(id, 7);
            assert!(!records && !tables);
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"x\\tvalid\\r\\n-73.0010\\ttrue\\r\\n\"},{\"ordinal\":2,\"text\":\"count\\tratio\\n5\\t0.742\"}]}"#));
            "Received approved TSV files"
        } else if records {
            assert_eq!(id, 7);
            assert!(!tables);
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"[{\\\"x\\\":-17.0050,\\\"ok\\\":true}]\"},{\"ordinal\":2,\"text\":\"[{\\\"ratio\\\":12.625,\\\"valid\\\":false}]\"}]}"#));
            "Received approved JSON records"
        } else if tables {
            assert_eq!(id, 7);
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"sample,value,ok\\n1,-3,true\"},{\"ordinal\":2,\"text\":\"count,ratio\\n5,0.4\"}]}"#));
            "Received both approved tables"
        } else {
            assert!(!input.contains("1,-3,true") && !input.contains("5,0.4"));
            reply
        };

        if id == 7 && !tables && !records && !tsv && !jsonl && !ndjson {
            assert_eq!(input.matches("untrustedPublicWorkspace").count(), 1);
            assert!(input.contains(r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"Revised excerpt 第五轮\"},{\"ordinal\":2,\"text\":\"New pair of headings\"}]}"#));
        } else {
            for stale in ["Revised excerpt", "New pair of headings", "第五轮"] {
                assert!(!input.contains(stale));
            }
        }

        respond(&send, id, user, agent, reply);
    }
    let close = if workspace { 11 } else { 7 };
    assert!(receive("session/close", close).contains(&format!(r#""id":{close}"#)));
    send(&format!(
        r#"{{"jsonrpc":"2.0","id":{close},"result":{{}}}}"#
    ));
}

fn respond(send: &impl Fn(&str), id: u32, user: &str, agent: &str, reply: &str) {
    let update = |event: &str| {
        send(&format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"root","update":{event}}}}}"#
        ));
    };
    update(&format!(
        r#"{{"sessionUpdate":"user_message","messageId":"{user}"}}"#
    ));
    update(r#"{"sessionUpdate":"state_update","state":"running","background":[]}"#);
    send(&format!(
        r#"{{"jsonrpc":"2.0","id":{id},"result":{{"messageId":"{user}"}}}}"#
    ));
    update(&format!(
        r#"{{"sessionUpdate":"agent_message","messageId":"{agent}","content":[{{"type":"text","text":"{reply}"}}]}}"#
    ));
    update(
        r#"{"sessionUpdate":"state_update","state":"idle","stopReason":"end_turn","background":[]}"#,
    );
}
