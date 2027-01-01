use super::*;
use serde_json::{Value, json};

const WORD: &str = include_str!("../../../plugins/taoffice-word/module.json");
const PPT: &str = include_str!("../../../plugins/taoffice-ppt/module.json");

#[test]
fn r2291_only_the_exact_word_and_presentation_manifests_are_accepted_for_each_binding() {
    for (slug, raw, other) in [("taoffice-word", WORD, PPT), ("taoffice-ppt", PPT, WORD)] {
        let target: Target = serde_json::from_value(json!(slug)).unwrap();
        let original: ModuleManifest = serde_json::from_str(raw).unwrap();
        let foreign: ModuleManifest = serde_json::from_str(other).unwrap();
        assert_eq!(serde_json::to_value(target).unwrap(), slug);
        assert_eq!(
            target.accepts(&original),
            current_platform() != "unsupported"
        );
        assert!(!target.accepts(&foreign));
        let peer: Value = serde_json::from_str(other).unwrap();
        for field in [
            "id",
            "slug",
            "name",
            "document",
            "version",
            "dataDir",
            "backupPaths",
        ] {
            let mut changed: Value = serde_json::from_str(raw).unwrap();
            changed[field] = peer[field].clone();
            assert!(
                !target.accepts(&serde_json::from_value(changed).unwrap()),
                "{slug} {field}"
            );
        }
        for (field, val) in [
            ("commands", json!(["file/open"])),
            ("vaultFixedKeys", json!(["doc"])),
            ("permissions", json!([PERMISSION, "fs.writeUserFile"])),
            (
                "entry",
                json!({"frontend":ENTRY,"protocol":1,"host":"other"}),
            ),
        ] {
            let mut changed: Value = serde_json::from_str(raw).unwrap();
            changed[field] = val;
            assert!(
                !target.accepts(&serde_json::from_value(changed).unwrap()),
                "{slug} {field}"
            );
        }
    }
}

#[test]
fn r2291_editors_with_a_native_host_remain_outside_the_approval() {
    for slug in [
        "taoffice-excel",
        "taoffice-project",
        "taoffice-video",
        "TaOffice-Word",
        "taoffice-ppt/",
    ] {
        assert!(serde_json::from_value::<Target>(json!(slug)).is_err());
    }
}
