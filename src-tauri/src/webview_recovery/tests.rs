use super::*;

#[test]
fn later_and_cooldown_keep_native_options_rediscoverable() {
    let mut entry = WindowRecovery::default();
    entry.lifecycle.terminated(0);
    let first = entry.begin_dialog().unwrap();
    assert!(entry.begin_dialog().is_none());
    assert!(entry.finish_dialog(first)); // Later
    let close = entry.begin_dialog().unwrap();
    assert!(entry.finish_dialog(close)); // Native close -> Retry
    let generation = entry.lifecycle.retry(1).unwrap();
    entry.lifecycle.timeout(generation);
    assert!(entry.lifecycle.retry(15_001).is_none());
    let retry_later = entry.begin_dialog().unwrap();
    assert!(entry.finish_dialog(retry_later));
    assert!(entry.lifecycle.retry(60_001).is_some());
}

#[test]
fn stale_dialogs_cannot_exit_or_reload_a_replaced_or_recrashed_window() {
    let mut old = WindowRecovery::default();
    old.lifecycle.terminated(0);
    let token = old.begin_dialog().unwrap();
    let mut replacement = WindowRecovery::default();
    replacement.lifecycle.terminated(0);
    let current = replacement.begin_dialog().unwrap();
    assert!(!replacement.finish_dialog(token));
    assert!(replacement.finish_dialog(current));
    old.lifecycle.retry(1);
    old.lifecycle.terminated(2);
    assert!(!old.finish_dialog(token));
    assert!(old.begin_dialog().is_some());
}

#[test]
fn native_close_buttons_distinguish_retry_exit_and_dismiss_on_all_dialog_backends() {
    for result in [
        MessageDialogResult::Yes,
        MessageDialogResult::Custom("重试界面".into()),
    ] {
        assert_eq!(close_choice(result, true), CloseChoice::Retry);
    }
    for result in [
        MessageDialogResult::No,
        MessageDialogResult::Custom("退出应用".into()),
    ] {
        assert_eq!(close_choice(result, true), CloseChoice::Exit);
    }
    for result in [
        MessageDialogResult::Cancel,
        MessageDialogResult::Custom("保留后台".into()),
        MessageDialogResult::Custom("unknown".into()),
    ] {
        assert_eq!(close_choice(result.clone(), true), CloseChoice::Keep);
        assert_eq!(close_choice(result, false), CloseChoice::Keep);
    }
    assert_eq!(
        close_choice(MessageDialogResult::Ok, false),
        CloseChoice::Exit
    );
    assert_eq!(
        close_choice(MessageDialogResult::Custom("重试界面".into()), false),
        CloseChoice::Keep
    );
}

#[test]
fn unicode_title_budget_matches_utf8_frontend_contract() {
    for title in [
        "中".repeat(170),
        "😀".repeat(128),
        format!("{}é", "x".repeat(510)),
    ] {
        let mut value = tab("unicode");
        value.title = title;
        assert!(
            validate_description(&Description {
                tabs: vec![value, tab("other")],
                active_tab_id: Some("other".into())
            })
            .is_ok()
        );
    }
    let mut value = tab("unicode");
    value.title = "中".repeat(171);
    assert!(
        validate_description(&Description {
            tabs: vec![value],
            active_tab_id: None
        })
        .is_err()
    );
}

fn tab(id: &str) -> TabDescription {
    TabDescription {
        id: id.into(),
        kind: "terminal".into(),
        title: "Shell".into(),
        saved_session_id: None,
        terminal_session_id: Some("same-process-session".into()),
    }
}

#[test]
fn description_accepts_empty_and_valid_selected_tab() {
    assert!(validate_description(&Description::default()).is_ok());
    assert!(
        validate_description(&Description {
            tabs: vec![tab("a")],
            active_tab_id: Some("a".into()),
        })
        .is_ok()
    );
}

#[test]
fn description_rejects_duplicate_empty_and_missing_active_id() {
    for description in [
        Description {
            tabs: vec![tab("a"), tab("a")],
            active_tab_id: None,
        },
        Description {
            tabs: vec![tab("")],
            active_tab_id: None,
        },
        Description {
            tabs: vec![tab("a")],
            active_tab_id: Some("b".into()),
        },
    ] {
        assert!(validate_description(&description).is_err());
    }
}

#[test]
fn description_enforces_count_and_field_budgets() {
    let mut description = Description {
        tabs: (0..MAX_TABS).map(|i| tab(&i.to_string())).collect(),
        active_tab_id: None,
    };
    assert!(validate_description(&description).is_ok());
    description.tabs.push(tab("overflow"));
    assert!(validate_description(&description).is_err());
    description.tabs = vec![tab("one")];
    description.tabs[0].title = "x".repeat(513);
    assert!(validate_description(&description).is_err());
}

#[test]
fn description_rejects_unapproved_fields_instead_of_caching_credentials() {
    assert!(
        serde_json::from_value::<TabDescription>(serde_json::json!({
            "id": "a", "kind": "terminal", "title": "Shell",
            "savedSessionId": null, "terminalSessionId": null, "password": "fixture-not-a-secret"
        }))
        .is_err()
    );
}
