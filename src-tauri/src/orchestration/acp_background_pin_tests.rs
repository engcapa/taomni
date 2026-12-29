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

#[test]
fn r441_completed_history_is_a_new_independent_opt_in_and_never_an_offline_capability() {
    let mut data = json!({"name":"history.qa","version":"2","workerSha256":"a".repeat(64),
        "cliSha256":"b".repeat(64),"backgroundHistoryResume":true});
    assert!(Pin::parse(&data.to_string()).is_err());
    data["activeResume"] = json!(true);
    assert!(Pin::parse(&data.to_string()).is_err());
    data["backgroundResume"] = json!(true);
    let history = Pin::parse(&data.to_string()).unwrap();
    assert_eq!(
        history.background_history_resume(),
        cfg!(target_os = "linux")
    );
    assert_eq!(
        history.preview()["backgroundHistoryResume"] == true,
        cfg!(target_os = "linux")
    );
    let mut old = data.clone();
    old.as_object_mut()
        .unwrap()
        .remove("backgroundHistoryResume");
    let legacy = Pin::parse(&old.to_string()).unwrap();
    assert_ne!(legacy.binding(), history.binding());
    assert!(!legacy.background_history_resume());
    assert!(legacy.preview()["backgroundHistoryResume"].is_null());
    for wrong in [
        json!(false),
        Value::Null,
        json!(1),
        json!({}),
        json!("true"),
    ] {
        data["backgroundHistoryResume"] = wrong;
        assert!(Pin::parse(&data.to_string()).is_err());
    }
    data["backgroundHistoryResume"] = json!(true);
    data["residentResume"] = json!(true);
    assert_ne!(
        Pin::parse(&data.to_string()).unwrap().binding(),
        history.binding()
    );
    for mode in [
        MAC_TEXT,
        WINDOWS_TEXT,
        "macos-wasi-workspace-v1",
        "windows-lpac-workspace-v1",
    ] {
        data["isolation"] = json!(mode);
        assert!(Pin::parse(&data.to_string()).is_err());
    }
}

#[test]
fn r451_tree_recovery_is_explicit_and_disjoint_from_direct_history_and_offline_modes() {
    let mut value = json!({"name":"tree.qa","version":"2","workerSha256":"a".repeat(64),
        "cliSha256":"b".repeat(64),"backgroundTreeResume":true});
    assert!(Pin::parse(&value.to_string()).is_err());
    value["activeResume"] = json!(true);
    assert!(Pin::parse(&value.to_string()).is_err());
    value["backgroundResume"] = json!(true);
    let tree = Pin::parse(&value.to_string()).unwrap();
    assert_eq!(tree.background_tree_resume(), cfg!(target_os = "linux"));
    assert_eq!(
        tree.preview()["backgroundTreeResume"] == true,
        cfg!(target_os = "linux")
    );
    let mut old = value.clone();
    old.as_object_mut().unwrap().remove("backgroundTreeResume");
    let direct = Pin::parse(&old.to_string()).unwrap();
    assert_ne!(tree.binding(), direct.binding());
    old["backgroundHistoryResume"] = json!(true);
    let mixed = Pin::parse(&old.to_string()).unwrap();
    assert_ne!(tree.binding(), mixed.binding());
    old["backgroundTreeResume"] = json!(true);
    assert!(Pin::parse(&old.to_string()).is_err());
    value["residentResume"] = json!(true);
    assert_ne!(
        Pin::parse(&value.to_string()).unwrap().binding(),
        tree.binding()
    );
    for raw in [
        json!(false),
        Value::Null,
        json!(1),
        json!("true"),
        json!({}),
    ] {
        value["backgroundTreeResume"] = raw;
        assert!(Pin::parse(&value.to_string()).is_err());
    }
    value["backgroundTreeResume"] = json!(true);
    for mode in [
        WINDOWS_TEXT,
        MAC_TEXT,
        "windows-lpac-workspace-v1",
        "macos-wasi-workspace-v1",
    ] {
        value["isolation"] = json!(mode);
        assert!(Pin::parse(&value.to_string()).is_err());
    }
}

#[test]
fn r471_tree_history_is_explicitly_bound_and_does_not_enable_direct_history() {
    let data = json!({"name":"tree.qa","version":"2","workerSha256":"a".repeat(64),
        "cliSha256":"b".repeat(64),"activeResume":true,"backgroundResume":true,
        "backgroundTreeResume":true,"backgroundTreeHistoryResume":true});
    let grant = Pin::parse(&data.to_string()).unwrap();
    assert_eq!(
        grant.background_tree_history_resume(),
        cfg!(target_os = "linux")
    );
    assert!(!grant.background_history_resume());
    assert_eq!(
        grant.preview()["backgroundTreeHistoryResume"] == true,
        cfg!(target_os = "linux")
    );
    let mut older = data.clone();
    older
        .as_object_mut()
        .unwrap()
        .remove("backgroundTreeHistoryResume");
    let tree = Pin::parse(&older.to_string()).unwrap();
    assert!(!tree.background_tree_history_resume());
    assert_ne!(grant.binding(), tree.binding());
    for key in ["backgroundTreeResume", "backgroundResume", "activeResume"] {
        let mut broken = data.clone();
        broken.as_object_mut().unwrap().remove(key);
        assert!(Pin::parse(&broken.to_string()).is_err());
    }
    for bad in [
        Value::Null,
        json!(false),
        json!("true"),
        json!(0),
        json!({}),
    ] {
        let mut broken = data.clone();
        broken["backgroundTreeHistoryResume"] = bad;
        assert!(Pin::parse(&broken.to_string()).is_err());
    }
    let mut direct = data.clone();
    direct["backgroundHistoryResume"] = json!(true);
    assert!(Pin::parse(&direct.to_string()).is_err());
    for mode in [
        MAC_TEXT,
        WINDOWS_TEXT,
        "macos-wasi-workspace-v1",
        "windows-lpac-workspace-v1",
    ] {
        let mut broken = data.clone();
        broken["isolation"] = json!(mode);
        assert!(Pin::parse(&broken.to_string()).is_err());
    }
}
