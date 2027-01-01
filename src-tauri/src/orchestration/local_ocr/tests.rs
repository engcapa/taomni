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
    let call = |target: &Arc<OrchestrationService>, label: &str, generation: &str, epoch| {
        run(
            target,
            label,
            Request {
                generation: generation.into(),
                context: id.clone(),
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
            region: None,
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
