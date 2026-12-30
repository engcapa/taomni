//! The additional prompts run on the existing stdin/stdout pair. The
//! third question gets a fresh version. The fourth must receive no file.
pub(super) fn complete(receive: impl Fn(&str, u32) -> String, send: impl Fn(&str)) {
    for (id, user, agent, reply) in [
        (5, "three", "version3", "New version received"),
        (6, "four", "both4", "Kept both versions"),
    ] {
        let input = receive("session/prompt", id);
        assert!(input.contains(&format!(r#""id":{id}"#)));
        assert!(input.contains(r#""sessionId":"root""#));
        assert!(input.contains(r#""text":"Now compare the headings""#));
        assert_eq!(
            input.matches(r#""text":"#).count(),
            if id == 5 { 2 } else { 1 }
        );
        for hidden in [
            "Fresh public excerpt",
            "第二轮",
            "public QA text",
            "review-only-qa",
            "approved-later-qa",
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
    assert!(receive("session/close", 7).contains(r#""id":7"#));
    send(r#"{"jsonrpc":"2.0","id":7,"result":{}}"#);
}
