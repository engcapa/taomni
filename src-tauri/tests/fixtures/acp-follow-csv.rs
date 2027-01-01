//! Fixed public transcript for two separate CSV grants. This module has no
//! I/O and is shared by the hosted LPAC, Linux and WASI protocol fixtures.
//! Compare the complete message. Do not normalize digits, quotes or CRLF.
const QUOTED_FIRST: &str = "Now compare quoted CSV then plain CSV";
const PLAIN_FIRST: &str = "Now compare plain CSV then quoted CSV";

const QUOTED: &str = r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"\\\"sample\\\",\\\"value\\\",\\\"ok\\\"\\r\\n\\\"1\\\",\\\"-91.00400\\\",\\\"true\\\"\\r\\n\\\"2\\\",\\\"7\\\",\\\"false\\\"\\r\\n\"},{\"ordinal\":2,\"text\":\"\\\"count\\\",\\\"ratio\\\"\\n\\\"5\\\",\\\"0.92400\\\"\"}]}"#;
const PLAIN: &str = r#"{\"untrustedPublicWorkspace\":[{\"ordinal\":1,\"text\":\"sample,value,ok\\r\\n1,-81.00400,true\\r\\n2,7,false\\r\\n\"},{\"ordinal\":2,\"text\":\"count,ratio\\n5,0.82400\"}]}"#;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    QuotedFirst,
    PlainFirst,
}

impl Order {
    pub(super) fn identify(input: &str) -> Option<Self> {
        match (input.contains(QUOTED_FIRST), input.contains(PLAIN_FIRST)) {
            (true, false) => Some(Self::QuotedFirst),
            (false, true) => Some(Self::PlainFirst),
            _ => None,
        }
    }

    // The workspace value is itself a serialized JSON document. serde_json
    // writes the outer maps in key order or in insertion order according
    // to the build. The numbered workspace block is a fixed struct in both.
    fn matches(self, input: &str, id: u32, body: Option<&str>) -> bool {
        let question = match self {
            Self::QuotedFirst => QUOTED_FIRST,
            Self::PlainFirst => PLAIN_FIRST,
        };
        let input = input.strip_suffix('\n').unwrap_or(input);
        for ordered in [false, true] {
            let content = |value: &str| {
                if ordered {
                    format!(r#"{{"type":"text","text":"{value}"}}"#)
                } else {
                    format!(r#"{{"text":"{value}","type":"text"}}"#)
                }
            };
            let mut prompt = content(question);
            if let Some(body) = body {
                prompt.push(',');
                prompt.push_str(&content(body));
            }
            let expected = if ordered {
                format!(
                    r#"{{"jsonrpc":"2.0","id":{id},"method":"session/prompt","params":{{"sessionId":"root","prompt":[{prompt}]}}}}"#
                )
            } else {
                format!(
                    r#"{{"id":{id},"jsonrpc":"2.0","method":"session/prompt","params":{{"prompt":[{prompt}],"sessionId":"root"}}}}"#
                )
            };
            if input == expected {
                return true;
            }
        }
        false
    }

    pub(super) fn reply(self, id: u32, input: &str) -> Option<&'static str> {
        let (body, message) = match (self, id) {
            (Self::QuotedFirst, 7) | (Self::PlainFirst, 9) => {
                (Some(QUOTED), "Received approved quoted CSV")
            }
            (Self::PlainFirst, 7) | (Self::QuotedFirst, 9) => {
                (Some(PLAIN), "Received approved plain CSV")
            }
            (Self::QuotedFirst, 8) => (None, "Retained approved quoted CSV"),
            (Self::PlainFirst, 8) => (None, "Retained approved plain CSV"),
            (_, 10) => (None, "Retained both approved CSV groups"),
            _ => return None,
        };
        self.matches(input, id, body).then_some(message)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercise the wire comparison independently of the sender, without
    // launching a worker, opening any files or accessing a session.
    fn frame(id: u32, question: &str, group: Option<&str>) -> String {
        let file = group.map_or_else(String::new, |text| {
            format!(r#",{{"text":"{text}","type":"text"}}"#)
        });
        format!(
            r#"{{"id":{id},"jsonrpc":"2.0","method":"session/prompt","params":{{"prompt":[{{"text":"{question}","type":"text"}}{file}],"sessionId":"root"}}}}"#
        )
    }

    #[test]
    fn r2296_only_two_orders_and_exactly_one_release_per_group() {
        for (order, text, first, second) in [
            (Order::QuotedFirst, QUOTED_FIRST, QUOTED, PLAIN),
            (Order::PlainFirst, PLAIN_FIRST, PLAIN, QUOTED),
        ] {
            let start = frame(7, text, Some(first));
            assert_eq!(Order::identify(&start), Some(order));
            assert!(order.reply(7, &start).is_some());
            assert!(order.reply(7, &frame(7, text, Some(second))).is_none());
            assert!(order.reply(9, &frame(9, text, Some(second))).is_some());
            assert!(order.reply(9, &frame(9, text, Some(first))).is_none());
            for id in [8, 10] {
                assert!(order.reply(id, &frame(id, text, None)).is_some());
                for block in [first, second] {
                    assert!(order.reply(id, &frame(id, text, Some(block))).is_none());
                }
            }
            assert!(order.reply(11, &frame(11, text, None)).is_none());
        }
        assert_eq!(Order::identify("Now compare the headings"), None);
        assert_eq!(
            Order::identify(&format!("{QUOTED_FIRST} {PLAIN_FIRST}")),
            None
        );
    }

    #[test]
    fn r2296_quoted_payload_requires_exact_spelling_and_has_no_metadata() {
        let original = frame(7, QUOTED_FIRST, Some(QUOTED));
        let order = Order::QuotedFirst;
        for (before, after) in [
            ("-91.00400", "-91.004"),
            (r#"\\r\\n"#, r#"\\n"#),
            (r#"false\\\"\\r\\n"#, r#"false\\\""#),
            (r#"\\\"sample\\\""#, "sample"),
            (r#"ordinal\":1"#, r#"ordinal\":2"#),
            (r#""id":7"#, r#""id":70"#),
            ("root", "other"),
            ("session/prompt", "session/new"),
            (r#""prompt":"#, r#""path":"one.csv","prompt":"#),
            (QUOTED_FIRST, PLAIN_FIRST),
        ] {
            let changed = original.replacen(before, after, 1);
            assert!(original != changed);
            assert!(order.reply(7, &changed).is_none());
        }
        assert!(order.reply(7, &(original.clone() + "\n")).is_some());
        assert!(order.reply(7, &(original + "\n\n")).is_none());
    }

    #[test]
    fn r2296_insertion_order_maps_preserve_the_same_numbered_block() {
        let input = format!(
            r#"{{"jsonrpc":"2.0","id":9,"method":"session/prompt","params":{{"sessionId":"root","prompt":[{{"type":"text","text":"{PLAIN_FIRST}"}},{{"type":"text","text":"{QUOTED}"}}]}}}}"#
        );
        assert_eq!(
            Order::PlainFirst.reply(9, &input),
            Some("Received approved quoted CSV")
        );
        assert!(
            Order::PlainFirst
                .reply(9, &input.replace("0.92400", "0.924"))
                .is_none()
        );
    }
}
