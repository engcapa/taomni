use super::*;
use serde_json::json;

fn signed_shape() -> ModuleManifest {
    let mut value: ModuleManifest =
        serde_json::from_str(include_str!("../../../plugins/calculator/module.json")).unwrap();
    // Windows packaging supplies the platform executable name.
    assert_eq!(value.entry.host.as_deref(), Some(ID));
    value.entry.host = Some(HOST.into());
    value
}

impl Reader {
    // An intentionally unbound test identity. It cannot pass current() or
    // grant a host call, even when the caller attaches a genuine registry.
    pub(crate) fn detached_for_test() -> Self {
        Self {
            registry: Weak::new(),
            host: Weak::new(),
            package: FrontendPin::detached(),
            instance: HostInstanceId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
            manifest: signed_shape(),
        }
    }
}

#[test]
fn r1186_rates_map_matches_the_current_release_and_read_data_only() {
    let value = signed_shape();
    assert_eq!(value.version, VERSION);
    assert_eq!(VERSION, "0.1.2");
    assert_eq!(supports(&value), current_platform() != "unsupported");
    assert_eq!(OPERATION, OperationKind::ReadData);
    assert_eq!(COMMAND, "calculator/rates/read");
    assert_ne!(OPERATION, OperationKind::WriteData);
}

#[test]
fn r1186_rates_rejects_manifest_shape_and_unaudited_release_drift() {
    let edits: [fn(&mut ModuleManifest); 18] = [
        |m| m.slug = "calc".into(),
        |m| m.id = "calculator".into(),
        |m| m.version = "0.1.1".into(),
        |m| m.version = "0.1.3".into(),
        |m| m.version = "0.1.2+dev".into(),
        |m| m.core_api_version = "2".into(),
        |m| m.entry.host = None,
        |m| m.entry.frontend = None,
        |m| m.entry.protocol = 2,
        |m| m.platforms.clear(),
        |m| {
            m.permissions.remove(PERMISSION);
        },
        |m| {
            m.permissions.insert("vault".into());
        },
        |m| {
            m.commands.remove(COMMAND);
        },
        |m| {
            m.commands.insert("calculator/rates/upload".into());
        },
        |m| m.snapshot = SnapshotMode::Rpc,
        |m| m.vault_fixed_keys.push("secret".into()),
        |m| m.data_dir = "plugins/other".into(),
        |m| m.backup_paths.clear(),
    ];
    for edit in edits {
        let mut value = signed_shape();
        edit(&mut value);
        assert!(!supports(&value));
    }
}

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 12, 7).unwrap()
}
fn cache() -> Value {
    json!({"schema":1,"date":"2026-11-30","base":"EUR","rates":{"EUR":"1","USD":"1.2","JPY":"175.12"}})
}

#[test]
fn r1186_rates_returns_only_validated_date_count_or_no_usable_snapshot() {
    assert!(matches!(
        project(Value::Null, today()),
        Ok(Summary::Unavailable)
    ));
    assert!(
        matches!(project(cache(),today()), Ok(Summary::Stored{date,currencies:3}) if date=="2026-11-30")
    );
    assert!(project(cache(), NaiveDate::from_ymd_opt(2026, 11, 29).unwrap()).is_err());
}

#[test]
fn r1186_rates_rejects_untrusted_reply_shape_calendar_and_invalid_numbers() {
    for (key, value) in [
        ("schema", json!(2)),
        ("date", json!("2026-11-31")),
        ("date", json!("2026-11-28")),
        ("date", json!("2026-12-08")),
        ("date", json!("2026-12-1")),
        ("base", json!("USD")),
        ("secret", json!("must-not-escape")),
        ("rates", json!({})),
        ("rates", json!({"EUR":"1","BTC":"1"})),
        ("rates", json!({"EUR":"2","USD":"1"})),
        ("rates", json!({"EUR":"1","USD":"1","x$!":"2"})),
    ] {
        let mut value0 = cache();
        value0[key] = value;
        assert!(project(value0, today()).is_err());
    }
    for bad in [
        json!(1),
        json!("0.0"),
        json!("-.1"),
        json!("1."),
        json!("0.0000000000001"),
        json!("1e4"),
        json!("1\n"),
    ] {
        let mut value = cache();
        value["rates"]["USD"] = bad;
        assert!(project(value, today()).is_err());
    }
}

#[test]
fn r1186_rates_bounds_the_host_map_and_drops_stale_process_identities() {
    let mut value = cache();
    for x in 0u8..62 {
        let key = format!("A{}{}", (b'A' + x / 26) as char, (b'A' + x % 26) as char);
        value["rates"][key] = json!("1");
    }
    assert!(project(value, today()).is_err());
    let registry = Arc::new(PluginRegistry::new("unopened-test-root"));
    assert!(Reader::detached_for_test().reverify(&registry).is_err());
}
