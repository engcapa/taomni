//! Host-declared optional authority has three states: absent, present
//! typed, and malformed. Null is never an alias for the first state.
use super::*;
use serde_json::json;

fn legacy() -> Value {
    json!({"name":"fixture","version":"2.0","workerSha256":"a".repeat(64),
        "cliSha256":"b".repeat(64)})
}

fn binding_for(raw: &Value) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(
        json!(["taomni.acp.v2.binding.v1", raw]).to_string(),
    ))
}

fn paired(parents: &[&str]) -> Value {
    let mut raw = legacy();
    for field in parents {
        raw[*field] = json!(true);
    }
    raw
}

#[test]
fn r2906_present_null_never_becomes_an_omitted_peer_authorization() {
    let base = legacy();
    let original = Pin::parse(&base.to_string()).unwrap();
    assert_eq!(serde_json::to_value(&original).unwrap(), base);
    assert_eq!(original.binding(), binding_for(&base));

    for (field, parents) in [
        ("isolation", &[][..]),
        ("activeResume", &[][..]),
        ("residentResume", &["activeResume"][..]),
        ("backgroundResume", &["activeResume"][..]),
        (
            "backgroundHistoryResume",
            &["activeResume", "backgroundResume"][..],
        ),
        (
            "backgroundTreeResume",
            &["activeResume", "backgroundResume"][..],
        ),
        (
            "backgroundTreeHistoryResume",
            &["activeResume", "backgroundResume", "backgroundTreeResume"][..],
        ),
    ] {
        let prior = paired(parents);
        let parsed = Pin::parse(&prior.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), prior);
        assert_eq!(parsed.binding(), binding_for(&prior));
        for invalid in [Value::Null, json!(0), json!([]), json!({})] {
            let mut broken = prior.clone();
            broken[field] = invalid;
            assert!(
                serde_json::from_value::<Pin>(broken.clone()).is_err(),
                "wire decoding erased malformed {field}: {}",
                broken[field]
            );
            assert!(Pin::parse(&broken.to_string()).is_err(), "{field}");
        }
        if field != "isolation" {
            for invalid in [json!(false), json!("true")] {
                let mut broken = prior.clone();
                broken[field] = invalid;
                assert!(Pin::parse(&broken.to_string()).is_err(), "{field}");
            }
        }
    }
    // In particular, a file-snapshot authority must not turn into an
    // ordinary managed peer by representing its isolation field as null.
    for (extra, duplicate) in [
        (
            format!(",\"isolation\":null,\"isolation\":\"{LINUX_WORKSPACE}\""),
            true,
        ),
        (
            format!(",\"isolation\":\"{LINUX_WORKSPACE}\",\"isolation\":null"),
            true,
        ),
        (",\"isolation\":null".into(), false),
    ] {
        let raw = format!("{}{extra}}}", base.to_string().trim_end_matches('}'));
        assert!(Pin::parse(&raw).is_err(), "duplicate={duplicate}");
    }
}

#[test]
fn r2907_omission_and_supported_typed_pin_values_keep_their_exact_wire_and_binding() {
    let raw = legacy();
    let parent = Pin::parse(&raw.to_string()).unwrap();
    assert_eq!(serde_json::to_value(&parent).unwrap(), raw);
    assert_eq!(parent.binding(), binding_for(&raw));
    assert_eq!(parent.preview().as_object().unwrap().len(), 3);
    for value in [
        LINUX_TEXT,
        LINUX_WORKSPACE,
        MAC_TEXT,
        MAC_WORKSPACE,
        WINDOWS_TEXT,
        WINDOWS_WORKSPACE,
    ] {
        let mut raw = legacy();
        raw["isolation"] = json!(value);
        let pin = Pin::parse(&raw.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&pin).unwrap(), raw);
        assert_eq!(pin.binding(), binding_for(&raw));
        assert_ne!(pin.binding(), parent.binding());
        assert!(pin.text_only());
        assert!(pin.check_options("acp-v2", &[]).is_ok());
        assert!(pin.check_options("acp-v2:other", &[]).is_err());
        assert!(
            pin.check_options("acp-v2", &["workspace:write".into()])
                .is_err()
        );
        assert!(!pin.active_resume());
    }
    for fields in [
        &["activeResume"][..],
        &["activeResume", "residentResume"][..],
        &["activeResume", "backgroundResume"][..],
        &[
            "activeResume",
            "backgroundResume",
            "backgroundHistoryResume",
        ][..],
        &["activeResume", "backgroundResume", "backgroundTreeResume"][..],
        &[
            "activeResume",
            "residentResume",
            "backgroundResume",
            "backgroundTreeResume",
            "backgroundTreeHistoryResume",
        ][..],
    ] {
        let raw = paired(fields);
        let pin = Pin::parse(&raw.to_string()).unwrap();
        assert_eq!(serde_json::to_value(&pin).unwrap(), raw);
        assert_eq!(pin.binding(), binding_for(&raw));
        assert_ne!(pin.binding(), parent.binding());
        let preview = pin.preview();
        for field in fields {
            assert_eq!(
                preview.get(*field).is_some(),
                cfg!(target_os = "linux"),
                "{field}"
            );
        }
        assert!(!pin.text_only());
    }
}

#[test]
fn r2908_host_configuration_denies_malformed_pin_before_plan_selection() {
    const CHILD: &str = "TAOMNI_TEST_ACP_PIN_VALUE_CHILD";
    if std::env::var_os(CHILD).is_some() {
        assert!(Pin::configured().is_err());
        assert!(Pin::for_plan("acp-v2", &[]).is_err());
        assert!(Pin::for_plan("acp-v2:alias", &[]).is_err());
        assert!(matches!(Pin::for_plan("unrelated", &[]), Ok(None)));
        return;
    }
    // Exercise the actual environment entry without changing another
    // concurrent test's environment or starting a provider binary.
    let executable = std::env::current_exe().unwrap();
    let (_, module) = module_path!().split_once("::").unwrap();
    let test =
        format!("{module}::r2908_host_configuration_denies_malformed_pin_before_plan_selection");
    for (field, parents) in [
        ("isolation", &[][..]),
        ("activeResume", &[][..]),
        ("residentResume", &["activeResume"][..]),
    ] {
        let mut raw = paired(parents);
        raw[field] = Value::Null;
        let out = std::process::Command::new(&executable)
            .args(["--exact", &test, "--test-threads=1"])
            .env(CHILD, "1")
            .env("TAOMNI_ORCH_ACP_BIN", &executable)
            .env("TAOMNI_ORCH_ACP_V2_PIN", raw.to_string())
            .env("TAOMNI_ORCH_PROVIDER_NETWORK", "deny")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && stdout.contains("1 passed"),
            "{field}: {stdout}\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}
