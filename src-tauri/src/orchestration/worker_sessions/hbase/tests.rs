use super::*;

pub(super) fn target() -> Target {
    serde_json::from_value(json!({
        "id":"feature_status","engine":"hbase","environment":"test","classification":"internal",
        "sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786",
        "host":"reader.example.test","port":8443,"principal":"worker_ro",
        "hbase":{"serviceId":"a".repeat(32),"namespace":"qa","table":"rollout",
            "row":"builds","family":"config","qualifier":"active","certificateSha256":"b".repeat(64)}
    })).unwrap()
}

#[test]
fn r541_java_and_core_share_the_exact_nonce_scope_digest_and_fixed_response() {
    let t = target();
    let nonce = "e".repeat(32);
    let digest = "f2d29a5bd0c0bdff1fff58d978a112183517fa277bbdd30a153cc9bcc1107b57";
    assert_eq!(t.preview()["scopeSha256"], digest);
    for (value, byte) in [(true, "1"), (false, "0")] {
        let body = format!("{nonce} {digest} {byte}\n");
        let projection = parse(body.as_bytes(), &nonce, &t, "review").unwrap();
        assert_eq!(
            projection.response(&t, "operation").unwrap(),
            json!({"action":"hbase.get","operationId":"operation","value":value})
        );
        let mut changed = t.clone();
        changed.hbase.as_mut().unwrap().row = "other".into();
        assert!(projection.response(&changed, "operation").is_err());
        assert!(parse(body.as_bytes(), &nonce, &changed, "review").is_err());
        assert!(parse(body.as_bytes(), &nonce, &t, "").is_err());
        assert!(parse(body.as_bytes(), &"d".repeat(32), &t, "review").is_err());
        for damaged in [
            body.trim().to_owned(),
            body.clone() + "\n",
            body.replace('\n', "\r\n"),
            body.replace(digest, &"0".repeat(64)),
            format!("{nonce} {digest} t\n"),
        ] {
            assert!(parse(damaged.as_bytes(), &nonce, &t, "review").is_err());
        }
    }
}

#[test]
fn r541_hbase_connection_requires_the_selected_https_reader_and_no_implicit_hops() {
    let t = target();
    let pin = t.hbase.as_ref().unwrap();
    let base = json!({"hbaseConnectionMode":"rest","dbSsl":true,
        "hbaseRestPath":PATH,"hbaseNamespace":"qa","hbaseAuthMethod":"simple"});
    assert!(pin.session(&base));
    for (k, v) in [
        ("dbSsl", json!(false)),
        ("hbaseNamespace", json!("other")),
        ("hbaseConnectionMode", json!("native")),
        ("hbaseConnectionMode", json!("thrift")),
        ("hbaseRestPath", json!("/other")),
        ("hbaseAuthMethod", json!("kerberos")),
        ("hbaseKeytabPath", json!("host")),
        ("hbaseEffectiveUser", json!("other")),
        ("proxyCommand", json!("external")),
        ("networkSettings", json!({"remoteForwards":[{}]})),
    ] {
        let mut altered = base.clone();
        altered[k] = v;
        assert!(!pin.session(&altered));
    }
}
