//! A duplicate update kind, session, message, block or text field can
//! otherwise be lost before the ordinary Value-based v2 decoder sees it.
pub(super) use super::super::json_fields::unique;

#[test]
fn r611_offline_text_refuses_duplicate_keys_even_inside_escaped_or_nested_content() {
    assert!(unique(br#"{"a":"b","c":[{}, 4.5, -3, true,null]}"#));
    for raw in [
        r#"{"method":"session/update","method":"other"}"#,
        r#"{"params":{"sessionId":"a","session\u0049d":"b"}}"#,
        r#"{"content":[{"text":"first","type":"text","text":"second"}]}"#,
        r#"{"a":1} {"a":2}"#,
    ] {
        assert!(!unique(raw.as_bytes()));
    }
}
