use super::*;
use serde_json::json;

#[test]
fn r401_background_policy_requires_an_explicit_active_pin_and_a_new_plan_identity() {
    let mut value = json!({"name":"fixture","version":"2.0","workerSha256":"a".repeat(64),
        "cliSha256":"b".repeat(64),"backgroundResume":true});
    assert!(Pin::parse(&value.to_string()).is_err());
    value["activeResume"] = json!(true);
    let once = Pin::parse(&value.to_string()).unwrap();
    assert_eq!(once.background_resume(), cfg!(target_os = "linux"));
    assert_eq!(
        once.preview()["backgroundResume"] == true,
        cfg!(target_os = "linux")
    );
    assert!(once.preview()["residentResume"].is_null());
    let mut prior = value.clone();
    prior.as_object_mut().unwrap().remove("backgroundResume");
    let legacy = Pin::parse(&prior.to_string()).unwrap();
    assert_ne!(legacy.binding(), once.binding());
    assert!(legacy.preview()["backgroundResume"].is_null());
    value["residentResume"] = json!(true);
    let both = Pin::parse(&value.to_string()).unwrap();
    assert_ne!(both.binding(), once.binding());
    assert_ne!(both.binding(), legacy.binding());
    for invalid in [
        Value::Null,
        json!(false),
        json!("true"),
        json!(1),
        json!({}),
    ] {
        value["backgroundResume"] = invalid;
        assert!(Pin::parse(&value.to_string()).is_err());
    }
    value["backgroundResume"] = json!(true);
    for name in [WINDOWS_TEXT, MAC_TEXT] {
        value["isolation"] = json!(name);
        assert!(Pin::parse(&value.to_string()).is_err());
    }
}
