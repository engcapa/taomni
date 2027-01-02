use super::*;
use crate::{orchestration::store::OrchestrationStore, plugin::ModuleManifest};
use taomni_local_voice_api::{Reply, Transcript};

fn id() -> String {
    Uuid::new_v4().to_string()
}
fn target() -> ModelSelection {
    ModelSelection {
        models_root: std::env::temp_dir(),
        model_id: "whisper-base".into(),
        language: "en".into(),
    }
}

#[test]
fn r671_owner_envelope_accepts_no_path_provider_cloud_or_untrusted_text_and_both_consent_flags_are_required()
 {
    let context = id();
    let review = id();
    let request = |command: Value| {
        serde_json::from_value::<Request>(
            json!({"generation":"g","subscriptionId":"sub","context":context,"command":command}),
        )
    };
    assert!(request(json!({"type":"choose"})).is_ok());
    assert!(
        request(
            json!({"type":"transcribe","confirmed":true,"acknowledgeLocal":true,"review":review})
        )
        .is_ok()
    );
    assert!(request(json!({"type":"transcribe","confirmed":true,"review":review})).is_err());
    assert!(request(json!({"type":"transcribe","acknowledgeLocal":true,"review":review})).is_err());
    for key in [
        "path",
        "wav",
        "pcm",
        "model",
        "language",
        "provider",
        "cloudOptIn",
        "egressPolicy",
        "draft",
        "dispatchId",
        "text",
        "secret",
        "upload",
    ] {
        let mut raw = json!({"type":"choose"});
        raw[key] = json!(true);
        assert!(request(raw).is_err());
    }
    for mode in [
        "start",
        "voice/start",
        "capture",
        "record",
        "send",
        "download",
        "open",
    ] {
        assert!(request(json!({"type":mode})).is_err());
    }
    assert!(request(json!({"type":"reveal","review":review,"text":"forged"})).is_err());
    assert!(request(json!({"type":"clear"})).is_ok());
    for stale in [
        String::new(),
        Uuid::nil().to_string(),
        "CCC3A104-3DAB-4839-8759-FFD3A7B7FF00".into(),
        context.replace('-', ""),
        format!(" {context}"),
    ] {
        assert!(!uuid(&stale));
    }
}

#[test]
fn r671_only_the_fixed_local_voice_package_without_extra_rpc_or_data_permissions_is_eligible() {
    let mut manifest: ModuleManifest =
        serde_json::from_str(include_str!("../../../plugins/ai-voice-local/module.json")).unwrap();
    let source_host = manifest.entry.host.clone().unwrap();
    if cfg!(windows) {
        assert!(!agent_voice::supports(&manifest));
        manifest.entry.host = Some(format!("{source_host}.exe"));
    }
    assert_eq!(
        agent_voice::supports(&manifest),
        manifest
            .platforms
            .contains(crate::plugin::current_platform())
    );
    for version in ["0.1.0", "0.1.2", "0.1.1+unreviewed"] {
        let mut changed = manifest.clone();
        changed.version = version.into();
        assert!(!agent_voice::supports(&changed), "{version}");
    }
    for mode in [
        "host",
        "other-platform",
        "minimum",
        "entry",
        "version",
        "role",
        "permission",
        "command",
        "extra",
        "vault",
        "backup",
        "missing",
    ] {
        let mut changed = manifest.clone();
        match mode {
            "host" => changed.entry.host = None,
            "other-platform" => {
                changed.entry.host = Some(if cfg!(windows) {
                    source_host.clone()
                } else {
                    format!("{source_host}.exe")
                });
            }
            "minimum" => changed.min_core_version = Some("9.0.0".into()),
            "entry" => changed.entry.frontend = Some("frontend/app.js".into()),
            "version" => changed.version = "0.0.1".into(),
            "role" => changed.slug = "voice".into(),
            "permission" => {
                changed.permissions.insert("fs.dataDir".into());
            }
            "command" => {
                changed.commands.remove(taomni_local_voice_api::START);
            }
            "extra" => {
                changed.commands.insert("voice/upload".into());
            }
            "vault" => {
                changed.vault_fixed_keys.push("other".into());
            }
            "backup" => changed.backup_paths.push("data".into()),
            _ => changed.platforms.clear(),
        }
        assert!(!agent_voice::supports(&changed), "{mode}");
    }
}

#[test]
fn r671_explicit_local_model_language_and_global_policy_do_not_admit_provider_or_model_fallback() {
    use authority::eligible;
    let mut config = target();
    for id in ["whisper-base", "whisper-base-q8"] {
        config.model_id = id.into();
        assert!(eligible(false, "local", id, "en", &config));
        assert!(!eligible(true, "local", id, "en", &config));
        assert!(!eligible(false, "online", id, "en", &config));
        assert!(!eligible(false, "local", id, "zh", &config));
        let entry = taomni_asr_models::model(id).unwrap();
        assert!(entry.bytes > 0 && entry.sha256.len() == 64);
        assert!(
            taomni_asr_models::version_path(&config.models_root, entry)
                .ends_with(PathBuf::from(id).join(entry.sha256).join(entry.filename))
        );
    }
    for bad in [
        "local-auto",
        "sensevoice-small",
        "deepgram",
        "whisper-medium",
        "sherpa-zipformer-zh-en",
        "unknown",
    ] {
        config.model_id = bad.into();
        assert!(!eligible(false, "local", bad, "en", &config));
    }
    let mut changed = target();
    changed.models_root = "relative".into();
    assert!(!eligible(false, "local", "whisper-base", "en", &changed));
    assert!(!eligible(false, "local", "whisper-base", "yue", &target()));
}

fn message(text: &str) -> Transcript {
    Transcript {
        provider: "whisper-base".into(),
        processing_ms: 123,
        text: text.into(),
        final_text: true,
    }
}

#[test]
fn r671_one_final_recognition_and_a_successful_completion_are_required_before_reveal() {
    let model = "whisper-base";
    let read = |first, second| transport::receive(first, second, model, 1);
    let valid = || Reply::Transcript(message("Public sample line"));
    let complete = || Reply::Complete(Ok(()));
    assert_eq!(
        read(valid(), complete()).unwrap().as_str(),
        "Public sample line"
    );
    assert!(read(complete(), valid()).is_err());
    assert!(read(valid(), valid()).is_err());
    assert!(read(valid(), Reply::Complete(Err("private host error".into()))).is_err());
    for wrong in [
        Transcript {
            final_text: false,
            ..message("Partial")
        },
        Transcript {
            provider: "whisper-base-q8".into(),
            ..message("Other")
        },
        Transcript {
            processing_ms: 90_001,
            ..message("Late")
        },
    ] {
        assert!(read(Reply::Transcript(wrong), complete()).is_err());
    }
}

#[test]
fn r671_never_release_unbounded_private_or_markup_text() {
    let safe = |text: &str| transport::projection(message(text), "whisper-base", 5);
    assert_eq!(
        safe("Short sentence\n第二行。").unwrap().as_str(),
        "Short sentence\n第二行。"
    );
    for text in [
        "",
        "  ",
        "note@example.invalid",
        "hidden＠example.invalid",
        "１２３４５６",
        "api-key 123",
        "https://example.invalid",
        "www.example.invalid",
        "API key is hidden",
        "Bearer abcdefghijkl",
        "(202) 555 0156",
        "a\r\nb",
        "link\u{200b}here",
        "\u{202e}hidden",
        "<script>",
        &"a".repeat(1025),
        &"z\n".repeat(33),
        &("a".repeat(1000) + "\n").repeat(5),
    ] {
        assert!(safe(text).is_err());
    }
}

fn ticket() -> Ticket {
    Ticket {
        context: id(),
        renderer: 2,
        subscription: "sub".into(),
        epoch: 1,
        id: id(),
        operation: id(),
        authorized_at: OnceLock::new(),
        started: now_ms(),
        until: Instant::now() + Duration::from_secs(TTL),
        phase: AtomicU8::new(CHOOSING),
        cancel: CancellationToken::new(),
        registry: Weak::new(),
        engine: Weak::new(),
        selection: target(),
        selected: OnceLock::new(),
        text: Mutex::new(Some(Zeroizing::new("ephemeral".into()))),
    }
}

#[test]
fn r671_selection_progress_is_single_use_and_bound_to_both_clocks_epoch_subscription_and_renderer()
{
    let mut entry = ticket();
    let valid = |t: &Ticket| t.bound("sub", &t.context, &t.id, 1, 2);
    assert!(valid(&entry));
    assert!(!entry.bound("different", &entry.context, &entry.id, 1, 2));
    assert!(!entry.bound("sub", &id(), &entry.id, 1, 2));
    assert!(!entry.bound("sub", &entry.context, &id(), 1, 2));
    assert!(!entry.bound("sub", &entry.context, &entry.id, 2, 2));
    assert!(!entry.bound("sub", &entry.context, &entry.id, 1, 3));
    for (from, to) in [
        (CHOOSING, REVIEW),
        (REVIEW, RUNNING),
        (RUNNING, READY),
        (READY, VISIBLE),
    ] {
        assert!(entry.transition(from, VISIBLE + 1).is_err());
        entry.transition(from, to).unwrap();
        assert!(entry.transition(from, to).is_err());
        assert!(entry.transition(to, from).is_err());
    }
    entry.until = Instant::now();
    assert!(!valid(&entry));
    entry = ticket();
    entry.started -= TTL as i64 * 1000;
    assert!(!valid(&entry));
    entry = ticket();
    entry.started += 5000;
    assert!(!valid(&entry));
}

#[test]
fn r671_cancellation_overtaking_chooser_late_replies_replacement_and_lifecycle_drop_private_output()
{
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let manager = &owner.local_voice;
    let cancelled = Arc::new(ticket());
    manager.clear("sub", &cancelled.context, None);
    assert!(manager.register(cancelled).is_err());
    let prior = Arc::new(ticket());
    manager.register(prior.clone()).unwrap();
    let current = Arc::new(ticket());
    manager.register(current.clone()).unwrap();
    assert!(prior.cancel.is_cancelled() && prior.text.lock().unwrap().is_none());
    manager.clear("sub", &current.context, Some(&prior.id));
    manager.clear("other", &current.context, Some(&current.id));
    assert!(current.live());
    owner
        .on_plugin_disable_or_upgrade("mail", now_ms())
        .unwrap();
    assert!(current.live());
    owner.on_plugin_disable_or_upgrade(SLUG, now_ms()).unwrap();
    assert!(!current.live() && current.text.lock().unwrap().is_none());
    let last = Arc::new(ticket());
    manager.register(last.clone()).unwrap();
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(last.cancel.is_cancelled() && last.text.lock().unwrap().is_none());
    assert!(owner.capture_request_epoch(COMMAND).is_err());
}

#[test]
fn r671_audit_has_no_payload_or_subscription_event_and_rejects_duplicate_changed_or_stale_authority()
 {
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let op = id();
    let end = now_ms() + 30_000;
    assert!(authority::authorize(&store, 1, end, &op).is_err());
    store.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(authority::authorize(&store, 1, now_ms() - 1, &op).is_err());
    let at = authority::authorize(&store, 1, end, &op).unwrap();
    assert!(authority::authorize(&store, 1, end, &op).is_err());
    store.conn.execute_batch("COMMIT").unwrap();
    assert!(store.events_since("g", 0, 20).unwrap().is_empty());
    let result: String = store
        .conn
        .query_row(
            "SELECT result FROM audit_log WHERE operation_id=?1 AND actor='desktop:main'
        AND policy='voice.owner.transcribe.v1' AND decision='authorized'",
            [&op],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        result,
        json!({"action":"voice.transcribe","desktopOnly":true,"egress":"local_llm_only"})
            .to_string()
    );
    authority::check_audit(&store, &op, at, end).unwrap();
    assert!(authority::check_audit(&store, &id(), at, end).is_err());
    assert!(authority::check_audit(&store, &op, at, now_ms() - 1).is_err());
    assert!(authority::check_audit(&store, &op, at - 1, end).is_err());
    store
        .conn
        .execute(
            "UPDATE audit_log SET actor='desktop:other' WHERE operation_id=?1",
            [&op],
        )
        .unwrap();
    assert!(authority::check_audit(&store, &op, at, end).is_err());
    store.conn.execute(
        "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
        SELECT operation_id,'desktop:main',policy,decision,result,created_at FROM audit_log WHERE operation_id=?1",
        [&op]).unwrap();
    assert!(authority::check_audit(&store, &op, at, end).is_err());
}

#[test]
fn r671_owner_voice_registration_is_desktop_only_and_does_not_replace_existing_ocr_or_worker_routes()
 {
    let source = include_str!("../../commands/orchestration.rs");
    for method in [
        "orchestration_local_voice",
        "orchestration_private_availability",
        "orchestration_local_ocr",
        "orchestration_note_session",
    ] {
        assert_eq!(source.matches(&format!("| \"{method}\"")).count(), 1);
        assert_eq!(source.matches(&format!("::{method},")).count(), 1);
    }
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    assert!(!advertised(&owner));
    let memory = owner.subscribe("main").unwrap();
    assert!(
        owner
            .private_availability("main", "g", &memory.subscription_id, "mail")
            .is_err()
    );
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let owner = OrchestrationService::open_persistent(&profile, "g").unwrap();
    for label in ["main", "notes-panel", "other"] {
        let sub = owner.subscribe(label).unwrap();
        let current = |target: &str, generation: &str, module: &str| {
            owner.private_availability(target, generation, &sub.subscription_id, module)
        };
        assert!(current("other", "g", "mail").is_err());
        assert!(current("main", "g", "unknown").is_err());
        assert!(current("main", "other", "screenshot").is_err());
        for module in ["mail", "screenshot", "ai-voice-local"] {
            let reply = current("main", "g", module);
            if label == "main" {
                assert_eq!(
                    reply.unwrap(),
                    json!({"generation":"g","subscriptionId":sub.subscription_id,
                    "module":module,"enabled":false,"draft":false,"calendar":false})
                );
            } else {
                assert!(reply.is_err());
            }
        }
        assert!(owner.unsubscribe_window(&sub.subscription_id, label));
        assert!(current("main", "g", "ai-voice-local").is_err());
        assert_eq!(sub.settings["personalVoice"], json!(false));
        assert!(
            !sub.capabilities
                .iter()
                .any(|name| name == "voice.ownerTranscribe")
        );
    }
}

#[test]
fn r671_exact_owner_media_is_not_code_egress_but_workers_windows_and_wider_grants_are_rejected() {
    use crate::orchestration::{
        contract::{AuthenticatedPrincipal, PrincipalRole},
        domain_auth::{authorize_domain_action, dispatch_has_public_code_egress},
        policy::{GrantScope, SensitivityLabel},
    };
    let store = OrchestrationStore::open_in_memory("g").unwrap();
    let now = now_ms();
    let original = AuthenticatedPrincipal::desktop_human("main", now);
    let public = |who: &AuthenticatedPrincipal, grant: &GrantScope| {
        dispatch_has_public_code_egress(&store, who, grant).unwrap()
    };
    for name in ["ocr.recognize", "voice.transcribe"] {
        let isolated = GrantScope {
            actions: [name.to_owned()].into_iter().collect(),
            permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
            permitted_destinations: ["local:desktop".to_owned()].into_iter().collect(),
            worktree_root: None,
            expires_at_ms: now + 120_000,
            vault_epoch: 1,
        };
        assert!(!public(&original, &isolated));
        // The real owner broker calls both policy checks, in order.
        let admit = |action: &str, dest: &str, epoch: u64, at: i64| {
            authorize_domain_action(
                &store,
                &isolated,
                action,
                &[SensitivityLabel::Confidential],
                dest,
                None,
                epoch,
                at,
            )
        };
        admit(name, "local:desktop", 1, now).unwrap();
        assert!(admit(name, "cloud:llm", 1, now).is_err());
        assert!(admit("mail.read", "local:desktop", 1, now).is_err());
        assert!(admit(name, "local:desktop", 2, now).is_err());
        assert!(admit(name, "local:desktop", 1, isolated.expires_at_ms).is_err());
        for changed in [
            AuthenticatedPrincipal::desktop_human("other", now),
            AuthenticatedPrincipal {
                role: PrincipalRole::Worker,
                ..original.clone()
            },
            AuthenticatedPrincipal {
                run_id: Some(id()),
                ..original.clone()
            },
            AuthenticatedPrincipal {
                dispatch_id: Some(id()),
                ..original.clone()
            },
            AuthenticatedPrincipal {
                device_id: None,
                ..original.clone()
            },
            AuthenticatedPrincipal {
                epoch: Some(1),
                ..original.clone()
            },
            AuthenticatedPrincipal {
                audience: "other".into(),
                ..original.clone()
            },
        ] {
            assert!(public(&changed, &isolated));
        }
        for dest in ["cloud:llm", "local:personal", "local", "local:workspace"] {
            let mut other = isolated.clone();
            other.permitted_destinations.insert(dest.to_owned());
            assert!(public(&original, &other));
            other.permitted_destinations.remove("local:desktop");
            assert!(public(&original, &other));
        }
        let mut other = isolated.clone();
        other.worktree_root = Some("project".into());
        assert!(public(&original, &other));
        let mut other = isolated.clone();
        other.actions.insert("mail.read".into());
        assert!(public(&original, &other));
        let mut other = isolated;
        other.permitted_labels.insert(SensitivityLabel::Internal);
        assert!(public(&original, &other));
        other
            .permitted_labels
            .remove(&SensitivityLabel::Confidential);
        assert!(public(&original, &other));
    }
}

#[test]
fn r2737_unsubscribe_erases_only_the_original_voice_ticket_without_waiting_for_polling() {
    let service = OrchestrationService::open_in_memory("g").unwrap();
    let manager = &service.local_voice;
    for (phase, by_window) in [
        (CHOOSING, true),
        (RUNNING, false),
        (READY, true),
        (VISIBLE, false),
    ] {
        let old = service.subscribe("main").unwrap().subscription_id;
        let current = service.subscribe("main").unwrap().subscription_id;
        let mut item = ticket();
        item.subscription = current.clone();
        item.phase.store(phase, Ordering::Release);
        let item = Arc::new(item);
        manager.register(item.clone()).unwrap();
        assert!(!service.unsubscribe_window(&current, "other"));
        assert!(service.unsubscribe(&old));
        assert!(item.live() && item.text.lock().unwrap().is_some());
        if by_window {
            assert!(service.unsubscribe_window(&current, "main"));
        } else {
            assert!(service.unsubscribe(&current));
        }
        assert!(item.cancel.is_cancelled());
        assert!(item.text.lock().unwrap().is_none());
        let mut late = ticket();
        late.subscription = current;
        late.context.clone_from(&item.context);
        assert!(manager.register(Arc::new(late)).is_err());
    }
}

#[test]
fn r2737_voice_availability_loss_cancels_a_job_but_an_unrelated_refresh_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("profile");
    crate::orchestration::store::snapshot::Directory::create(&profile).unwrap();
    let service = OrchestrationService::open_persistent(&profile, "g").unwrap();
    let subscription = service.subscribe("main").unwrap().subscription_id;
    let mut item = ticket();
    item.subscription = subscription.clone();
    let item = Arc::new(item);
    service.local_voice.register(item.clone()).unwrap();
    let read = |module| {
        service
            .private_availability("main", "g", &subscription, module)
            .unwrap()
    };
    assert_eq!(read("screenshot")["enabled"], false);
    assert!(item.live());
    assert_eq!(read("ai-voice-local")["enabled"], false);
    assert!(item.cancel.is_cancelled());
    assert!(item.text.lock().unwrap().is_none());
    assert!(service.has_subscription(&subscription));
}
