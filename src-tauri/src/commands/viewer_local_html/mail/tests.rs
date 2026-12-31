use super::*;
use crate::viewer::local_html::service::Registry;
use serde_json::json;
use std::{cell::Cell, sync::Arc};

#[test]
fn each_duration_requires_its_own_explicit_native_choice_in_either_language() {
    for language in [Language::Zh, Language::En] {
        for expected in [Allow::Once, Allow::Session, Allow::Persistent] {
            let mut prompts = 0;
            let result = choose(
                language,
                || true,
                |prompt| {
                    prompts += 1;
                    assert_ne!(prompt.first, prompt.second);
                    assert_ne!(prompt.deny, prompt.first);
                    assert_ne!(prompt.deny, prompt.second);
                    let first = match prompts {
                        1 => {
                            assert!(prompt.message.contains("taomni-plugin-mail"));
                            expected != Allow::Once
                        }
                        2 => {
                            assert!(prompt.message.contains("Mail"));
                            expected == Allow::Session
                        }
                        _ => panic!("unexpected prompt"),
                    };
                    let caption = if first { prompt.first } else { prompt.second };
                    MessageDialogResult::Custom(caption.into())
                },
            );
            assert_eq!(result, Some(expected));
            assert_eq!(prompts, if expected == Allow::Once { 1 } else { 2 });
        }
    }
}

#[test]
fn cancel_unknown_labels_and_lost_ownership_never_allow_or_trigger_a_later_prompt() {
    use MessageDialogResult::{Cancel, Custom, No, Ok, Yes};
    for language in [Language::Zh, Language::En] {
        for round in [1, 2] {
            for result in [
                Cancel,
                Yes,
                No,
                Ok,
                Custom(language.request().deny.into()),
                Custom("Unknown".into()),
                Custom(
                    if round == 1 {
                        language.duration()
                    } else {
                        language.request()
                    }
                    .second
                    .into(),
                ),
            ] {
                let mut prompts = 0;
                assert_eq!(
                    choose(
                        language,
                        || true,
                        |prompt| {
                            prompts += 1;
                            if prompts == round {
                                result.clone()
                            } else {
                                Custom(prompt.first.into())
                            }
                        }
                    ),
                    None
                );
                assert_eq!(prompts, round);
            }
            let allowed = Cell::new(round == 2);
            let mut prompts = 0;
            assert_eq!(
                choose(
                    language,
                    || allowed.get(),
                    |prompt| {
                        allowed.set(false);
                        prompts += 1;
                        Custom(prompt.first.into())
                    }
                ),
                None
            );
            assert_eq!(prompts, round - 1);
        }
    }
}

#[test]
fn mail_requests_never_accept_renderer_proof_or_enter_the_ordinary_path() {
    let owner = Owner::new(&Arc::new(Registry::default()), "profile");
    for request in [
        json!({"op":"reviewMail","instance":"i","path":"file.htm","requestId":"a","language":"zh"}),
        json!({"op":"reopenMail","instance":"i","id":"d","generation":9}),
        json!({"op":"mailPermission","instance":"i"}),
        json!({"op":"revokeMail","instance":"i","revision":"r"}),
    ] {
        let decoded = serde_json::from_value::<Request>(request.clone()).unwrap();
        assert_eq!(
            super::super::operation(&owner, "main", decoded)
                .unwrap_err()
                .detail_id,
            "native-mail-required"
        );
        for extra in [
            "source",
            "owner",
            "caller",
            "scope",
            "choice",
            "authority",
            "actor",
            "expectedFile",
            "profile",
            "identity",
            "identityId",
            "readOnlyReason",
            "allowScripts",
            "approved",
        ] {
            let mut forged = request.clone();
            forged[extra] = json!("unexpected");
            assert!(
                serde_json::from_value::<Request>(forged).is_err(),
                "{extra}"
            );
        }
        let mut incomplete = request.clone();
        incomplete.as_object_mut().unwrap().remove("instance");
        assert!(serde_json::from_value::<Request>(incomplete).is_err());
    }
    for invalid in [
        json!({"op":"revokeMail","instance":"i"}),
        json!({"op":"reviewMail","instance":"i","path":"file.htm","requestId":"a","language":"custom"}),
        json!({"op":"reopenMail","instance":"i","path":"file.htm","id":"d","generation":9}),
        json!({"op":"reopenMail","instance":"i","id":"d"}),
    ] {
        assert!(serde_json::from_value::<Request>(invalid).is_err());
    }
}
