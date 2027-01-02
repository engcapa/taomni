use super::*;
use crate::orchestration::store::{OrchestrationStore, snapshot::Directory};
use crate::plugin::ModuleManifest;
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use std::fs;

fn sample() -> Vec<u8> {
    let mut data = Vec::new();
    PngEncoder::new(&mut data)
        .write_image(
            &[9, 22, 40, 0, 45, 66, 78, 255, 0, 0, 0, 128],
            3,
            1,
            ExtendedColorType::Rgba8,
        )
        .unwrap();
    data
}

fn source() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let profile = root.join("profile");
    Directory::create(&profile).unwrap();
    let docs = root.join("docs");
    fs::create_dir(&docs).unwrap();
    let path = docs.join("Sample-示例.PNG");
    fs::write(&path, sample()).unwrap();
    (temp, profile, path)
}

#[test]
fn r326_private_ocr_has_no_path_input_or_cloud_delivery_and_only_the_pinned_manifest() {
    let id = Uuid::new_v4().to_string();
    assert!(valid_id(&id));
    for other in [
        String::new(),
        Uuid::nil().to_string(),
        format!(" {id}"),
        id.replace('-', ""),
    ] {
        assert!(!valid_id(&other));
    }
    let request = |command: Value| {
        serde_json::from_value::<Request>(json!({
            "generation":"g","context":id,"command":command
        }))
    };
    assert!(request(json!({"type":"choose"})).is_ok());
    assert!(request(json!({"type":"pixels","review":id,"confirmed":true})).is_ok());
    for command in [
        json!({"type":"choose","path":"a.png"}),
        json!({"type":"choose","image":"eA=="}),
        json!({"type":"choose","cloudOptIn":true}),
        json!({"type":"pixels","review":id}),
        json!({"type":"pixels","review":id,"confirmed":"true"}),
        json!({"type":"reveal","review":id,"text":"untrusted"}),
        json!({"type":"check","review":id,"egressPolicy":"allow_cloud_llm"}),
        json!({"type":"clear","action":"ocr.recognize"}),
        json!({"type":"upload"}),
    ] {
        assert!(request(command).is_err());
    }
    let mut record: ModuleManifest =
        serde_json::from_str(include_str!("../../../plugins/screenshot/module.json")).unwrap();
    let source = record.entry.host.clone().unwrap();
    if cfg!(windows) {
        assert!(!supports(&record));
        record.entry.host = Some(format!("{source}.exe"));
    }
    assert_eq!(
        supports(&record),
        record.platforms.contains(crate::plugin::current_platform())
    );
    for update in [
        (|m: &mut ModuleManifest| m.platforms.clear()) as fn(&mut ModuleManifest),
        |m| m.min_core_version = Some("9.0.0".into()),
        |m| m.vault_fixed_keys.push("other".into()),
        |m| m.data_schema_version += 1,
        |m| m.data_dir = "plugins/other".into(),
        |m| m.removal_candidate = true,
        |m| m.version = "0.1.7".into(),
        |m| m.version = "0.1.6+unreviewed".into(),
        |m| m.backup_paths.push("extra".into()),
        |m| {
            m.commands.insert("screenshot/upload".into());
        },
        |m| {
            m.commands.remove(taomni_screenshot_api::PROBE_OCR);
            m.commands.insert("screenshot/another".into());
        },
    ] {
        let mut changed = record.clone();
        update(&mut changed);
        assert!(!supports(&changed));
    }
    let mut swapped = record.clone();
    swapped.entry.host = Some(if cfg!(windows) {
        source
    } else {
        format!("{source}.exe")
    });
    assert!(!supports(&swapped));
    let mut other = record.clone();
    other.version = "0.1.5".into();
    assert!(!supports(&other));
    other = record.clone();
    other.entry.frontend = Some("frontend/other.js".into());
    assert!(!supports(&other));
    other = record.clone();
    other.commands.remove(taomni_screenshot_api::RECOGNIZE);
    assert!(!supports(&other));
    other = record;
    other.permissions.insert("network".into());
    assert!(!supports(&other));
}

#[test]
fn r326_normalization_drops_hidden_colors_and_rechecks_the_exact_file_even_after_equal_replacement()
{
    let (_temp, profile, path) = source();
    let file = Choice::review(&profile, &path).unwrap();
    assert_eq!(file.name, "Sample-示例.PNG");
    assert_eq!(file.bytes(), sample().len());
    assert_eq!((file.width, file.height), (3, 1));
    assert_eq!(file.digest.len(), 64);
    let out = file.pixels(&profile).unwrap();
    let decoded = image::load_from_memory(&out).unwrap();
    assert_eq!(decoded.color(), image::ColorType::Rgb8);
    assert_eq!(
        decoded.to_rgb8().as_raw(),
        &[255, 255, 255, 45, 66, 78, 127, 127, 127]
    );
    fs::rename(&path, path.with_extension("old")).unwrap();
    fs::write(&path, sample()).unwrap();
    assert!(file.pixels(&profile).is_err());
    let file = Choice::review(&profile, &path).unwrap();
    let mut changed = sample();
    changed[38] ^= 1;
    fs::write(&path, changed).unwrap();
    assert!(file.pixels(&profile).is_err());
}

#[test]
fn r326_private_ocr_rejects_profile_overlap_aliases_animation_and_unbounded_decoding() {
    let (_temp, profile, path) = source();
    let home = profile.parent().unwrap();
    for wrong in [
        profile.join("example.png"),
        home.join("image.png"),
        path.with_file_name("example.txt"),
        path.with_file_name(".hidden.png"),
        path.with_file_name("sum\u{2066}mary.png"),
    ] {
        fs::write(&wrong, sample()).unwrap();
        assert!(Choice::review(&profile, &wrong).is_err());
    }
    #[cfg(unix)]
    {
        let link = path.with_file_name("aliased.png");
        std::os::unix::fs::symlink(&path, &link).unwrap();
        assert!(Choice::review(&profile, &link).is_err());
    }
    let alias = path.with_file_name("other.png");
    fs::hard_link(&path, &alias).unwrap();
    assert!(Choice::review(&profile, &path).is_err());
    fs::remove_file(&alias).unwrap();
    for kind in [b"acTL", b"fcTL", b"zTXt", b"iTXt", b"iCCP"] {
        let mut data = sample();
        data.splice(33..33, [&[0u8; 4][..], kind, &[0u8; 4]].concat());
        fs::write(&path, data).unwrap();
        assert!(Choice::review(&profile, &path).is_err());
    }
    for (offset, bytes) in [
        (16, 0u32.to_be_bytes()),
        (20, 3073u32.to_be_bytes()),
        (33, u32::MAX.to_be_bytes()),
    ] {
        let mut data = sample();
        data[offset..offset + 4].copy_from_slice(&bytes);
        fs::write(&path, data).unwrap();
        assert!(Choice::review(&profile, &path).is_err());
    }
    let mut data = sample();
    data.extend_from_slice(b"trailing");
    fs::write(&path, data).unwrap();
    assert!(Choice::review(&profile, &path).is_err());
    fs::File::create(&path)
        .unwrap()
        .set_len(4 * 1024 * 1024 + 1)
        .unwrap();
    assert!(Choice::review(&profile, &path).is_err());
}

#[test]
fn r326_wrong_window_owner_generation_or_queued_vault_epoch_cannot_open_or_obtain_pixels() {
    let (_temp, profile, _path) = source();
    let owner = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
    let other = Arc::new(OrchestrationService::open_read_only(&profile, "g").unwrap());
    let id = Uuid::new_v4().to_string();
    let subscription = owner.subscribe("main").unwrap().subscription_id;
    let call = |target: &Arc<OrchestrationService>, label: &str, generation: &str, epoch| {
        run(
            target,
            label,
            Request {
                generation: generation.into(),
                context: id.clone(),
                subscription: Some(subscription.clone()),
                command: Command::Choose {},
            },
            Some(epoch),
            || panic!("an unauthorized request reached the chooser"),
        )
    };
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    for (target, label, generation) in [
        (&owner, "main", "old"),
        (&owner, "tools", "g"),
        (&other, "main", "g"),
        (&owner, "main", "g"),
    ] {
        assert_eq!(
            target.subscribe(label).unwrap().settings["personalOcr"],
            false
        );
        assert!(call(target, label, generation, epoch).is_err());
    }
    owner.on_vault_locked(now_ms()).unwrap();
    assert_eq!(
        owner.capture_request_epoch(COMMAND).unwrap_err().code,
        ErrorCode::VaultLocked
    );
    owner.on_vault_unlocked();
    assert_eq!(
        call(&owner, "main", "g", epoch).unwrap_err().code,
        ErrorCode::VaultLocked
    );
}

#[test]
fn r326_one_release_and_reveal_are_bound_to_the_current_context_clock_and_module_lifetime() {
    let (_temp, profile, path) = source();
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let id = || Uuid::new_v4().to_string();
    let open = |expires, until| {
        let file = OnceLock::new();
        assert!(file.set(Choice::review(&profile, &path).unwrap()).is_ok());
        let item = Arc::new(Review {
            context: id(),
            review: id(),
            epoch: 1,
            expires,
            until,
            pin: FrontendPin::detached(),
            registry: Weak::new(),
            file,
            source: Source::Png {
                subscription: id(),
                operation: id(),
            },
            phase: AtomicU8::new(ISSUED),
        });
        *owner.local_ocr.active.lock().unwrap() = Some(item.clone());
        item
    };
    let fresh = || open(now_ms() + 10000, Instant::now() + Duration::from_secs(10));
    let get = |item: &Review| owner.local_ocr.get(&item.context, &item.review, 1);
    assert!(
        get(&open(
            now_ms() - 1,
            Instant::now() + Duration::from_secs(60)
        ))
        .is_err()
    );
    assert!(get(&open(now_ms() + 10000, Instant::now())).is_err());
    let prior = fresh();
    let item = fresh();
    assert!(get(&prior).is_err());
    owner.local_ocr.clear(&prior.context, None);
    assert!(get(&item).is_ok());
    assert!(item.verify(&owner).is_err());
    assert!(owner.local_ocr.get(&item.context, &item.review, 2).is_err());
    assert!(owner.local_ocr.get(&id(), &item.review, 1).is_err());
    assert!(
        owner
            .local_ocr
            .get(&item.context, &prior.review, 1)
            .is_err()
    );
    assert!(pixels(&owner, &item, false).is_err());
    assert!(item.transition(DELIVERED, VISIBLE).is_err());
    item.transition(ISSUED, LOADING).unwrap();
    assert!(item.transition(ISSUED, LOADING).is_err());
    item.transition(LOADING, DELIVERED).unwrap();
    item.transition(DELIVERED, VISIBLE).unwrap();
    assert!(item.transition(DELIVERED, VISIBLE).is_err());
    owner
        .on_plugin_disable_or_upgrade("mail", now_ms())
        .unwrap();
    assert!(get(&item).is_ok());
    owner.on_plugin_disable_or_upgrade(SLUG, now_ms()).unwrap();
    assert!(get(&item).is_err());
    let item = fresh();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(get(&item).is_err());
}

#[test]
fn r326_ocr_and_draft_events_keep_only_sequence_positions_for_non_main_audiences() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    for event in [
        "domain.personal.read",
        "domain.personal.draft",
        "domain.personal.ocr",
        "public.change",
    ] {
        s.append_event(
            None,
            "private",
            4,
            event,
            &json!({"desktopOnly":true,"action":"test"}),
            now_ms(),
        )
        .unwrap();
    }
    let mut events = s.events_since("g", 0, 10).unwrap();
    assert_eq!(events.len(), 4);
    assert_eq!(events[1].event_type, "domain.personal.draft");
    s.redact_main_only_events(&mut events).unwrap();
    for (i, e) in events[..3].iter().enumerate() {
        assert_eq!(e.seq, (i + 1).to_string());
        assert_eq!(e.event_type, "projection.invalidated");
        assert!(e.entity_id.is_empty());
        assert_eq!(e.revision, "0");
        assert!(e.projection.is_null() && e.run_id.is_none());
    }
    assert_eq!(events[3].event_type, "public.change");
}

#[test]
fn r2718_png_requests_and_cleanup_cannot_cross_owners_or_dismiss_a_later_review() {
    let directory = tempfile::tempdir().unwrap();
    let profile = directory.path().join("profile");
    Directory::create(&profile).unwrap();
    let owner = Arc::new(OrchestrationService::open_persistent(&profile, "g").unwrap());
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let context = Uuid::new_v4().to_string();
    let first = owner.subscribe("main").unwrap().subscription_id;
    let next = owner.subscribe("main").unwrap().subscription_id;
    let other = owner.subscribe("tools").unwrap().subscription_id;
    let request = |label: &str, subscription: Option<&str>, command| {
        run(
            &owner,
            label,
            Request {
                generation: "g".into(),
                context: context.clone(),
                subscription: subscription.map(str::to_owned),
                command,
            },
            Some(epoch),
            || panic!("no chooser for an unapproved binding"),
        )
    };
    for value in [
        Value::Null,
        json!(1),
        json!(""),
        json!(" leading"),
        json!("x".repeat(65)),
    ] {
        assert!(
            serde_json::from_value::<Request>(json!({
                "generation":"g","context":context,"subscription":value,"command":{"type":"choose"}
            }))
            .is_err()
        );
    }
    for supplied in [
        None,
        Some("unknown"),
        Some(other.as_str()),
        Some(first.as_str()),
    ] {
        assert!(request("main", supplied, Command::Choose {}).is_err());
    }
    let install = |id: &str| {
        let item = Arc::new(Review {
            context: context.clone(),
            review: Uuid::new_v4().to_string(),
            epoch,
            expires: now_ms() + 30000,
            until: Instant::now() + Duration::from_secs(30),
            pin: FrontendPin::detached(),
            registry: Weak::new(),
            file: OnceLock::new(),
            source: Source::Png {
                subscription: id.to_owned(),
                operation: Uuid::new_v4().to_string(),
            },
            phase: AtomicU8::new(ISSUED),
        });
        *owner.local_ocr.active.lock().unwrap() = Some(item.clone());
        item
    };
    let active = || owner.local_ocr.active.lock().unwrap().is_some();
    let item = install(&first);
    assert!(item.source.accepts(Some(&first)));
    assert!(!item.source.accepts(None));
    assert!(!item.source.accepts(Some(&next)));
    assert!(request("tools", Some(&first), Command::Clear {}).is_err());
    for wrong in [None, Some(next.as_str()), Some(other.as_str())] {
        request("main", wrong, Command::Clear {}).unwrap();
        assert!(active());
    }
    assert!(!owner.unsubscribe_window(&first, "tools"));
    assert!(active());
    request("main", Some(&first), Command::Clear {}).unwrap();
    assert!(!active());
    install(&next);
    assert!(owner.unsubscribe_window(&first, "main"));
    request("main", Some(&first), Command::Clear {}).unwrap();
    owner.local_ocr.clear(&context, Some(&item.review));
    assert!(active());
    assert!(owner.unsubscribe(&next));
    assert!(!active());
    let fresh = owner.subscribe("main").unwrap().subscription_id;
    install(&fresh);
    assert!(owner.unsubscribe_window(&fresh, "main"));
    assert!(!active());
}

#[test]
fn r2719_png_audits_exactly_one_private_authorization_without_a_refresh_or_sensitive_fields() {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let id = Uuid::new_v4().to_string();
    let deadline = now_ms() + 30000;
    let authorize = |id: &str, expires| region::record_png(&store, id, 1, expires);
    let count = || {
        store
            .conn
            .query_row("SELECT count(*) FROM audit_log", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert!(authorize(&id, deadline).is_err());
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(authorize("file.png", deadline).is_err());
    assert!(authorize(&id, now_ms() - 1).is_err());
    assert_eq!(count(), 0);
    authorize(&id, deadline).unwrap();
    assert!(authorize(&id, deadline).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    assert_eq!(count(), 1);
    let record: String = store
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE operation_id=?1 AND actor='desktop:main'
         AND policy='personal.ocr' AND decision='authorized' AND created_at>0",
            [&id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&record).unwrap(),
        json!({"action":"ocr.recognize","status":"authorized","desktopOnly":true,"egress":"local_llm_only"})
    );
    assert!(store.events_since("g", 0, 10).unwrap().is_empty());
    store
        .conn
        .execute_batch(
            "BEGIN IMMEDIATE;
        CREATE TEMP TRIGGER png_tamper AFTER INSERT ON audit_log BEGIN
        UPDATE audit_log SET result='{}' WHERE id=NEW.id; END;",
        )
        .unwrap();
    assert!(authorize(&Uuid::new_v4().to_string(), deadline).is_err());
    store.conn.execute_batch("ROLLBACK").unwrap();
    assert_eq!(count(), 1);
    assert!(store.events_since("g", 0, 10).unwrap().is_empty());
}
