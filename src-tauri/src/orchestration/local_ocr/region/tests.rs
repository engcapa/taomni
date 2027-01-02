use super::*;
use crate::orchestration::contract::AuthenticatedPrincipal;
use crate::orchestration::domain_auth::dispatch_has_public_code_egress;

fn main_screen() -> Display {
    Display {
        id: 90815031,
        step: 1,
        scale: 1.0f32.to_bits(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        primary: true,
    }
}

fn rect() -> Rect {
    Rect {
        x: 130,
        y: 5,
        width: 80,
        height: 40,
    }
}

fn ticket() -> Ticket {
    let t = Ticket::new("private-subscription".to_owned());
    assert!(t.layout.set(Layout::new(&[main_screen()]).unwrap()).is_ok());
    t
}

#[test]
fn r1151_the_owner_selects_exactly_one_region_without_device_identifiers_or_caller_pixels() {
    let screen = main_screen();
    let one = Layout::new(&[screen]).unwrap();
    let next = Layout::new(&[screen]).unwrap();
    let view = &one.project()[0];
    assert_eq!(view.as_object().unwrap().len(), 7);
    assert!(!view.to_string().contains("90815031"));
    let id = view["display"].as_str().unwrap();
    assert!(valid_id(id));
    assert_eq!(one.resolve(&[screen], id, rect()).unwrap(), 0);
    assert!(next.resolve(&[screen], id, rect()).is_err());
    assert!(one.resolve(&[screen], "90815031", rect()).is_err());
    let selection =
        json!({"type":"capture","display":id,"review":"review","region":rect(),"confirmed":true});
    assert!(serde_json::from_value::<Command>(selection.clone()).is_ok());
    for prop in [
        "image",
        "path",
        "bytes",
        "png",
        "destination",
        "cloudOptIn",
        "window",
        "digest",
    ] {
        let mut other = selection.clone();
        other[prop] = json!("invalid");
        assert!(serde_json::from_value::<Command>(other).is_err());
    }
    for prop in ["x", "y", "width", "height"] {
        for value in [
            json!(-1),
            json!("1"),
            json!(1.5),
            json!(4294967296_i64),
            json!(null),
        ] {
            let mut other = selection.clone();
            other["region"][prop] = value;
            assert!(serde_json::from_value::<Command>(other).is_err());
        }
    }
    let mut other = selection;
    other["region"]["z"] = json!(1);
    assert!(serde_json::from_value::<Command>(other).is_err());
    assert!(
        serde_json::from_value::<Command>(
            json!({"type":"screens","subscription":"sub","monitor":1})
        )
        .is_err()
    );
    assert!(
        serde_json::from_value::<Command>(
            json!({"type":"recognizeRegion","review":"review","confirmed":true})
        )
        .is_err()
    );
}

#[test]
fn r1151_physical_pixels_only_map_to_exact_points_and_scale_changes_cancel_selection() {
    let display = Display {
        step: 2,
        scale: 2.0f32.to_bits(),
        ..main_screen()
    };
    let area = Rect {
        x: 100,
        y: 98,
        width: 640,
        height: 120,
    };
    assert_eq!(
        display.native_area(area).unwrap(),
        Rect {
            x: 50,
            y: 49,
            width: 320,
            height: 60
        }
    );
    for wrong in [
        Rect { x: 1, ..area },
        Rect { y: 1, ..area },
        Rect { width: 15, ..area },
        Rect { height: 57, ..area },
    ] {
        assert!(display.native_area(wrong).is_err());
    }
    let other = Display {
        x: -1920,
        id: 7,
        primary: false,
        ..main_screen()
    };
    assert!(Layout::new(&[display, other]).is_err());
    let original = Layout::new(&[display]).unwrap();
    let changed = Display {
        scale: 1.0f32.to_bits(),
        ..display
    };
    assert!(
        original
            .resolve(&[changed], &original.0[0].1, area)
            .is_err()
    );
}

#[test]
fn r1151_layout_changes_mirrors_and_reordering_never_redirect_the_selected_pixels() {
    let a = main_screen();
    let b = Display {
        id: 3,
        x: -1920,
        primary: false,
        ..a
    };
    let layout = Layout::new(&[a, b]).unwrap();
    let id = &layout.0[1].1;
    assert_eq!(layout.resolve(&[a, b], id, rect()).unwrap(), 1);
    for change in [
        Display { id: 4, ..b },
        Display { x: -1921, ..b },
        Display { y: -1, ..b },
        Display { width: 1919, ..b },
        Display { height: 1079, ..b },
        Display { primary: true, ..b },
    ] {
        assert!(layout.resolve(&[a, change], id, rect()).is_err());
    }
    assert!(layout.resolve(&[a], id, rect()).is_err());
    assert!(layout.resolve(&[b, a], id, rect()).is_err());
    assert!(Layout::new(&[]).is_err());
    assert!(Layout::new(&[a; 9]).is_err());
    for invalid in [
        Display { id: a.id, ..b },
        Display { x: -1919, ..b },
        Display { height: 0, ..b },
        Display { width: 32769, ..b },
        Display { primary: true, ..b },
        Display { y: i32::MIN, ..b },
    ] {
        assert!(Layout::new(&[a, invalid]).is_err());
    }
}

#[test]
fn r1151_capture_requires_positive_bounded_area_and_never_the_whole_screen() {
    let a = main_screen();
    let small = Display {
        width: 90,
        height: 45,
        ..a
    };
    let tiny = Rect {
        x: 0,
        y: 0,
        width: 90,
        height: 45,
    };
    assert!(!small.accepts(tiny));
    assert!(small.accepts(Rect { width: 89, ..tiny }));
    let edge = Rect {
        x: 1919,
        y: 1079,
        width: 1,
        height: 1,
    };
    assert!(a.accepts(edge));
    for invalid in [
        Rect { x: 1920, ..edge },
        Rect { y: 1080, ..edge },
        Rect { width: 0, ..edge },
        Rect { height: 0, ..edge },
        Rect {
            x: u32::MAX,
            ..edge
        },
        Rect {
            y: u32::MAX,
            ..edge
        },
        Rect {
            width: u32::MAX,
            ..edge
        },
        Rect {
            height: u32::MAX,
            ..edge
        },
        Rect {
            x: 0,
            y: 0,
            width: 1024,
            height: 1025,
        },
    ] {
        assert!(!a.accepts(invalid));
    }
    let large = Display {
        width: 4096,
        height: 4096,
        ..a
    };
    assert!(large.accepts(Rect {
        width: 2048,
        height: 512,
        ..edge
    }));
    assert!(!large.accepts(Rect {
        width: 2049,
        ..edge
    }));
    assert!(!large.accepts(Rect {
        height: 2049,
        ..edge
    }));
    assert!(!Display { x: 32767, ..large }.accepts(edge));
}

#[test]
fn r1151_local_x11_never_uses_remote_displays_wayland_portals_or_other_screens() {
    use native::local_x11;
    assert!(local_x11(Some(":0"), None, false));
    assert!(local_x11(Some(":111.0"), Some("x11"), false));
    for name in [
        "",
        ":",
        ":1.1",
        "localhost:10",
        "127.0.0.1:0",
        ":0\n",
        " :0",
        ":10000",
        ":0.0.0",
    ] {
        assert!(!local_x11(Some(name), Some("x11"), false));
    }
    assert!(!local_x11(None, None, false));
    assert!(!local_x11(Some(":0"), Some("wayland"), false));
    assert!(!local_x11(Some(":0"), Some("tty"), false));
    assert!(!local_x11(Some(":0"), Some("x11"), true));
}

#[test]
fn r1151_encode_preserves_only_opaque_selected_rgb_and_refuses_mismatched_native_dimensions() {
    let area = Rect {
        width: 3,
        height: 1,
        ..rect()
    };
    let pixels = || Zeroizing::new(vec![72, 30, 46, 255, 11, 19, 143, 0, 99, 161, 149, 220]);
    let data = native::encode(area, (3, 1), pixels()).unwrap();
    assert_eq!(data[25], 2);
    let rgb = image::load_from_memory(&data).unwrap().into_rgb8();
    assert_eq!(rgb.dimensions(), (3, 1));
    assert_eq!(rgb.into_raw(), vec![72, 30, 46, 0, 0, 0, 0, 0, 0]);
    assert!(native::encode(area, (1, 3), pixels()).is_err());
    assert!(native::encode(area, (3, 1), Zeroizing::new(vec![0; 16])).is_err());
    assert!(native::encode(area, (3, 1), Zeroizing::new(vec![0; 8])).is_err());
    assert!(
        native::encode(
            Rect {
                height: u32::MAX,
                ..area
            },
            (3, u32::MAX),
            pixels()
        )
        .is_err()
    );
}

#[test]
fn r1151_new_capture_grant_is_exclusive_to_the_person_and_does_not_extend_file_or_worker_scope() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let person = AuthenticatedPrincipal::desktop_human("main", now_ms());
    let mut grant = GrantScope {
        actions: [CAPTURE.to_owned()].into_iter().collect(),
        permitted_destinations: ["local:desktop".to_owned()].into_iter().collect(),
        permitted_labels: [SensitivityLabel::Confidential].into_iter().collect(),
        worktree_root: None,
        vault_epoch: 4,
        expires_at_ms: now_ms() + 30000,
    };
    let other = AuthenticatedPrincipal::desktop_human("tools", now_ms());
    assert!(!dispatch_has_public_code_egress(&s, &person, &grant).unwrap());
    assert!(dispatch_has_public_code_egress(&s, &other, &grant).unwrap());
    grant.actions.insert(ACTION.into());
    assert!(dispatch_has_public_code_egress(&s, &person, &grant).unwrap());
    grant.actions.remove(ACTION);
    grant.permitted_destinations.insert("cloud:llm".into());
    assert!(dispatch_has_public_code_egress(&s, &person, &grant).unwrap());
    grant.permitted_destinations.remove("cloud:llm");
    grant.permitted_labels.insert(SensitivityLabel::Internal);
    assert!(dispatch_has_public_code_egress(&s, &person, &grant).unwrap());
    grant.permitted_labels.remove(&SensitivityLabel::Internal);
    grant.worktree_root = Some("/work".into());
    assert!(dispatch_has_public_code_egress(&s, &person, &grant).unwrap());
}

#[test]
fn r1151_region_requires_two_independent_single_use_authorizations_without_private_audit_content() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let t = ticket();
    let write = |action| access::record(&s, &t, action, 7, now_ms() + 30000);
    assert!(write(CAPTURE).is_err());
    s.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    assert!(write(ACTION).is_err());
    assert!(write("untrusted").is_err());
    assert!(access::record(&s, &t, CAPTURE, 7, now_ms() - 1).is_err());
    assert!(access::record(&s, &Ticket::new("a".into()), CAPTURE, 7, now_ms() + 30000).is_err());
    write(CAPTURE).unwrap();
    assert!(write(CAPTURE).is_err());
    assert!(write(ACTION).is_err());
    let digest = "3".repeat(64);
    t.digest.set(digest.clone()).unwrap();
    assert!(t.matches(&digest));
    assert!(!t.matches(&"4".repeat(64)));
    write(ACTION).unwrap();
    assert!(write(ACTION).is_err());
    s.conn.execute_batch("COMMIT").unwrap();
    let (count,rows):(i64,String)=s.conn.query_row(
        "SELECT count(*),group_concat(result) FROM audit_log WHERE actor='desktop:main' AND policy='personal.region'",
        [],|row|Ok((row.get(0)?,row.get(1)?))).unwrap();
    assert_eq!(count, 2);
    assert!(rows.contains(CAPTURE) && rows.contains(ACTION));
    for hidden in [&digest, &t.subscription, &t.layout.get().unwrap().0[0].1] {
        assert!(!rows.contains(hidden));
    }
    for hidden in ["width", "display", "png", "digest", "region", "90815031"] {
        assert!(!rows.contains(hidden));
    }
}

#[test]
fn r1151_missing_or_modified_capture_receipt_cannot_start_recognition() {
    let s = OrchestrationStore::open_in_memory("g").unwrap();
    let t = ticket();
    s.conn.execute_batch("BEGIN IMMEDIATE").unwrap();
    let write = |action| access::record(&s, &t, action, 7, now_ms() + 30000);
    write(CAPTURE).unwrap();
    t.digest.set("b".repeat(64)).unwrap();
    s.conn
        .execute(
            "UPDATE audit_log SET result='{}' WHERE operation_id=?1",
            [&t.capture_operation],
        )
        .unwrap();
    assert!(write(ACTION).is_err());
    s.conn
        .execute(
            "DELETE FROM audit_log WHERE operation_id=?1",
            [&t.capture_operation],
        )
        .unwrap();
    assert!(write(ACTION).is_err());
    s.conn.execute_batch("ROLLBACK").unwrap();
}

#[test]
fn r1151_reveal_and_recognition_do_not_precede_capture_and_a_vault_change_drops_the_ticket() {
    let owner = OrchestrationService::open_in_memory("g").unwrap();
    let handle = owner.subscribe("main").unwrap();
    let t = ticket();
    let item = Arc::new(Review {
        context: Uuid::new_v4().to_string(),
        review: Uuid::new_v4().to_string(),
        epoch: 5,
        expires: now_ms() + 30000,
        until: Instant::now() + Duration::from_secs(30),
        pin: FrontendPin::detached(),
        registry: Weak::new(),
        file: OnceLock::new(),
        source: Source::Region(t),
        phase: AtomicU8::new(ISSUED),
    });
    *owner.local_ocr.active.lock().unwrap() = Some(item.clone());
    let current = || owner.local_ocr.get(&item.context, &item.review, 5);
    assert!(current().is_ok());
    assert!(item.transition(CAPTURED, APPROVING).is_err());
    assert!(item.transition(DELIVERED, VISIBLE).is_err());
    item.transition(ISSUED, LOADING).unwrap();
    assert!(item.transition(ISSUED, LOADING).is_err());
    item.transition(LOADING, CAPTURED).unwrap();
    assert!(item.transition(DELIVERED, VISIBLE).is_err());
    item.transition(CAPTURED, APPROVING).unwrap();
    assert!(item.transition(CAPTURED, APPROVING).is_err());
    item.transition(APPROVING, DELIVERED).unwrap();
    item.transition(DELIVERED, VISIBLE).unwrap();
    assert!(item.transition(DELIVERED, VISIBLE).is_err());
    assert!(item.verify(&owner).is_err());
    assert_eq!(handle.settings["personalRegion"], false);
    owner.on_vault_locked(now_ms()).unwrap();
    assert!(current().is_err());
}

#[test]
fn r1151_unrelated_windows_and_old_subscriptions_never_get_a_screen_inventory() {
    let owner = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
    let main = owner.subscribe("main").unwrap().subscription_id;
    let tools = owner.subscribe("tools").unwrap().subscription_id;
    let epoch = owner.capture_request_epoch(COMMAND).unwrap();
    let check = |label: &str, id: &str| {
        run(
            &owner,
            label,
            Request {
                generation: "g".into(),
                context: Uuid::new_v4().to_string(),
                subscription: None,
                command: Command::Screens {
                    subscription: id.into(),
                },
            },
            Some(epoch),
            || panic!("no file picker"),
        )
    };
    assert!(check("tools", &main).is_err());
    assert!(check("main", &tools).is_err());
    assert!(owner.unsubscribe(&main));
    assert!(check("main", &main).is_err());
    owner.on_vault_locked(now_ms()).unwrap();
    owner.on_vault_unlocked();
    assert!(check("main", &main).is_err());
}
