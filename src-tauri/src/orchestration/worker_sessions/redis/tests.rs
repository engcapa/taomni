use super::*;
use serde_json::{Value, json};

pub(super) fn entry(flags: bool) -> Value {
    let keys = if flags {
        json!(["qa_flags:review"])
    } else {
        json!(["qa_flags:review", "qa_flags:unused"])
    };
    json!({"id":if flags{"flag"}else{"keys"},"engine":"redis","environment":"test","classification":"internal",
        "sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f","credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "host":"127.0.0.1","port":6379,"serverMajor":7,"principal":"flag_reader",
        "redis":{"projection":if flags{"boolean"}else{"keys"},"serverVersion":"7.0.15",
            "runId":"a".repeat(40),"keys":keys,"databaseIndex":0}})
}

#[test]
fn r136_only_exact_bounded_keys_and_literal_flags_are_admitted() {
    let parse = |raw| super::super::catalog::parse(&json!([raw]).to_string());
    let valid = entry(true);
    let t = parse(valid.clone()).unwrap().remove(0);
    assert_eq!(t.scope().action(), "redis.get");
    assert_eq!(t.preview()["redis"], valid["redis"]);
    assert!(t.preview().get("database").is_none());
    for change in [
        json!({"keys":[]}),
        json!({"keys":["key1","key2"]}),
        json!({"keys":["*"]}),
        json!({"keys":["x::*"]}),
        json!({"databaseIndex":1}),
        json!({"serverVersion":"6.2.1"}),
        json!({"runId":"x".repeat(40)}),
        json!({"projection":"get"}),
        json!({"url":"other"}),
        json!({"keys":["a\r\nb"]}),
    ] {
        let mut bad = valid.clone();
        bad["redis"]
            .as_object_mut()
            .unwrap()
            .extend(change.as_object().unwrap().clone());
        assert!(parse(bad).is_err(), "{change}");
    }
    let mut bad = entry(false);
    bad["redis"]["keys"] = json!(["duplicate", "duplicate"]);
    assert!(parse(bad).is_err());
    let mut bad = valid.clone();
    bad["principal"] = json!("default");
    assert!(parse(bad).is_err());
    let mut bad = valid.clone();
    bad["database"] = json!("other");
    assert!(parse(bad).is_err());
    let mut bad = valid.clone();
    bad["redis"]["projection"] = json!("keys");
    bad["redis"]["keys"] = json!((0..17).map(|n| format!("key{n}")).collect::<Vec<_>>());
    assert!(parse(bad).is_err());
    assert_eq!(boolean(b"true"), Ok(true));
    assert_eq!(boolean(b"false"), Ok(false));
    for s in [
        b"".as_slice(),
        b"FALSE",
        b"True",
        b"true\0",
        b"true1",
        b"secret",
        b"1",
        b"false ",
    ] {
        assert!(boolean(s).is_err());
    }
}

#[test]
fn r136_result_is_derived_only_from_indices_of_approved_keys() {
    let t: Target = serde_json::from_value(entry(false)).unwrap();
    for invalid in [
        Projection::Keys(vec![1, 0]),
        Projection::Keys(vec![0, 0]),
        Projection::Keys(vec![2]),
        Projection::Flag(true),
        Projection::Columns(vec![]),
    ] {
        assert!(invalid.response(&t, "id").is_err());
    }
    let present = Projection::Keys(vec![0]).response(&t, "id").unwrap();
    assert_eq!(
        present,
        json!({"operationId":"id","action":"redis.list_keys","keys":["qa_flags:review"]})
    );
    let flag: Target = serde_json::from_value(entry(true)).unwrap();
    assert!(Projection::Keys(vec![]).response(&flag, "id").is_err());
    assert_eq!(
        Projection::Flag(false).response(&flag, "id").unwrap(),
        json!({
        "operationId":"id","action":"redis.get","key":"qa_flags:review","value":false})
    );
}
