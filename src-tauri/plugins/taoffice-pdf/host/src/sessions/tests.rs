use super::*;
use crate::edits::{Annotation, FormInput};

const ORDER_FORM: &[u8] =
    include_bytes!("../../../../../../qa-ui-auto-tests/fixtures/taoffice/order-form.pdf");
const LOCKED_FORM: &[u8] =
    include_bytes!("../../../../../../qa-ui-auto-tests/fixtures/taoffice/locked-order-form.pdf");
const REDACTION_REVIEW: &[u8] =
    include_bytes!("../../../../../../qa-ui-auto-tests/fixtures/taoffice/redaction-review.pdf");

#[test]
fn extracts_the_current_page_by_id_and_writes_the_remaining_pages_as_a_clean_revision() {
    let mut editor = Editor::open("Order.pdf".into(), ORDER_FORM, None).unwrap();
    editor
        .apply(
            0,
            vec![
                Action::Field {
                    name: "Contact".into(),
                    value: FormInput::Text("Split contact".into()),
                },
                Action::Move {
                    page_id: 1,
                    index: 1,
                },
            ],
        )
        .unwrap();
    assert!(editor.extracted_bytes(&[1, 1]).is_err());
    assert!(editor.extracted_bytes(&[99]).is_err());
    let bytes = editor.extracted_bytes(&[1]).unwrap();
    let extracted = Editor::open("Part B.pdf".into(), &bytes, None).unwrap();
    let part = extracted.engine.get(extracted.document).unwrap();
    assert_eq!(part.info.pages.len(), 1);
    assert!(
        part.text_lines(0)
            .iter()
            .any(|line| line.text.contains("Purchase request"))
    );
    assert_eq!(
        part.form
            .iter()
            .find(|field| field.name == "Contact")
            .unwrap()
            .value,
        ["Split contact"],
    );
    assert_eq!(editor.page_order, [2, 1]);

    editor
        .apply(1, vec![Action::RemovePages { page_ids: vec![1] }])
        .unwrap();
    let remaining = editor.candidate_bytes().unwrap();
    assert!(!remaining.starts_with(ORDER_FORM));
    let reopened = Editor::open("Part A.pdf".into(), &remaining, None).unwrap();
    let part = reopened.engine.get(reopened.document).unwrap();
    assert_eq!(part.info.pages.len(), 1);
    assert!(
        part.text_lines(0)
            .iter()
            .any(|line| line.text.contains("Delivery details"))
    );
    assert!(part.form.iter().all(|field| field.name != "Contact"));
}

#[test]
fn permanently_removes_redacted_objects_and_keeps_encryption_and_live_content() {
    const PASSWORD: &str = "qa-review-open";
    const MARKER: &str = "REVIEW-SENSITIVE-TEXT-4C81";
    let mut editor = Editor::open("Review.pdf".into(), REDACTION_REVIEW, Some(PASSWORD)).unwrap();
    let original = editor.engine.get(editor.document).unwrap();
    let protection = original.security_summary().unwrap();
    assert!(original.allows_modification() && original.allows_annotation());
    assert!(
        original
            .text_lines(0)
            .iter()
            .any(|line| line.text.contains(MARKER))
    );
    assert!(
        original
            .editable_objects(0)
            .unwrap()
            .iter()
            .any(|object| object.content_type == "image")
    );
    editor
        .apply(
            0,
            vec![Action::Field {
                name: "ReviewContact".into(),
                value: FormInput::Text("Confirmed reviewer".into()),
            }],
        )
        .unwrap();
    let previous = editor.candidate_bytes().unwrap();
    assert!(previous.starts_with(REDACTION_REVIEW) && previous.len() > REDACTION_REVIEW.len());
    let prior = SnapshotKey {
        id: Uuid::nil(),
        snapshot_id: Uuid::from_u128(1),
        revision: 1,
    };
    editor.snapshot = Some(Snapshot {
        id: prior.snapshot_id,
        revision: prior.revision,
        bytes: previous.clone(),
    });
    editor.mark_saved(prior).unwrap();

    editor
        .apply(
            1,
            vec![
                Action::Annotate {
                    quads: vec![],
                    color: None,
                    page_id: 1,
                    kind: Annotation::Redact,
                    points: vec![[28.0, 120.0], [330.0, 205.0]],
                    text: String::new(),
                },
                Action::Move {
                    page_id: 2,
                    index: 0,
                },
                Action::Sanitize,
                Action::ApplyRedactions,
            ],
        )
        .unwrap();
    assert_eq!(editor.page_order, [2, 1]);
    let rewritten = editor.candidate_bytes().unwrap();
    assert!(!rewritten.starts_with(REDACTION_REVIEW));
    assert_eq!(
        rewritten
            .windows(5)
            .filter(|bytes| *bytes == b"%%EOF")
            .count(),
        1
    );
    assert!(Editor::open("Review.pdf".into(), &rewritten, None).is_err());
    assert!(Editor::open("Review.pdf".into(), &rewritten, Some("incorrect")).is_err());
    let reopened = Editor::open("Review.pdf".into(), &rewritten, Some(PASSWORD)).unwrap();
    let document = reopened.engine.get(reopened.document).unwrap();
    assert_eq!(document.security_summary().unwrap(), protection);
    assert_eq!(document.info.pages[0].rotation, 90);
    assert_eq!(document.redaction_marks(), 0);
    let text = |page| {
        document
            .text_lines(page)
            .into_iter()
            .map(|line| line.text)
            .collect::<Vec<_>>()
            .join(" ")
    };
    assert!(text(0).contains("Keep this second page"));
    assert!(text(1).contains("Keep this appointment"));
    assert!(!text(1).contains(MARKER));
    assert!(
        !document
            .editable_objects(1)
            .unwrap()
            .iter()
            .any(|object| object.content_type == "image")
    );
    assert_eq!(
        document
            .form
            .iter()
            .find(|field| field.name == "ReviewContact")
            .unwrap()
            .value,
        ["Confirmed reviewer"]
    );
}

#[test]
fn rebases_pdfcraft_after_disk_acknowledgement_and_reopens_native_form_values() {
    let mut editor = Editor::open("Order.pdf".into(), ORDER_FORM, None).unwrap();
    let id = Uuid::nil();
    let key = SnapshotKey {
        id,
        snapshot_id: Uuid::from_u128(1),
        revision: 1,
    };
    editor
        .apply(
            0,
            vec![Action::Field {
                name: "Contact".into(),
                value: FormInput::Text("First revision".into()),
            }],
        )
        .unwrap();
    let first = editor.engine.save_bytes(editor.document).unwrap();
    editor.engine.check_save(editor.document, &first).unwrap();
    editor.snapshot = Some(Snapshot {
        id: key.snapshot_id,
        revision: key.revision,
        bytes: first.clone(),
    });
    editor.mark_saved(key).unwrap();
    assert!(!editor.engine.get(editor.document).unwrap().dirty);
    assert!(
        editor
            .apply(
                0,
                vec![Action::Rotate {
                    page_id: 1,
                    degrees: 90
                }]
            )
            .is_err()
    );

    editor
        .apply(
            1,
            vec![
                Action::Field {
                    name: "Contact".into(),
                    value: FormInput::Text("Second revision".into()),
                },
                Action::Field {
                    name: "Approved".into(),
                    value: FormInput::Check(true),
                },
            ],
        )
        .unwrap();
    let second = editor.engine.save_bytes(editor.document).unwrap();
    assert!(second.starts_with(&first));
    editor.engine.check_save(editor.document, &second).unwrap();
    let reopened = Editor::open("Order.pdf".into(), &second, None).unwrap();
    let details = reopened.engine.get(reopened.document).unwrap();
    let contact = details
        .form
        .iter()
        .find(|field| field.name == "Contact")
        .unwrap();
    let approved = details
        .form
        .iter()
        .find(|field| field.name == "Approved")
        .unwrap();
    assert_eq!(contact.value, ["Second revision"]);
    assert!(approved.value.iter().any(|value| value != "Off"));
}

#[test]
fn verifies_and_retains_the_original_page_identity_through_history() {
    let mut editor = Editor::open("Order.pdf".into(), ORDER_FORM, None).unwrap();
    assert_eq!(
        editor.engine.get(editor.document).unwrap().info.pages[0].rotation,
        0
    );
    editor
        .apply(
            0,
            vec![Action::Rotate {
                page_id: 1,
                degrees: 90,
            }],
        )
        .unwrap();
    assert_eq!(editor.page_order, vec![1, 2]);
    assert_eq!(
        editor.engine.get(editor.document).unwrap().info.pages[0].rotation,
        90
    );
    editor.history(1, false).unwrap();
    assert_eq!(
        editor.engine.get(editor.document).unwrap().info.pages[0].rotation,
        0
    );
    editor.history(2, true).unwrap();
    assert_eq!(
        editor.engine.get(editor.document).unwrap().info.pages[0].rotation,
        90
    );
}

#[test]
fn saves_and_rebases_a_restricted_form_without_changing_pdf_protection() {
    let mut editor = Editor::open("Order.pdf".into(), LOCKED_FORM, Some("open-order")).unwrap();
    let original = editor.engine.get(editor.document).unwrap();
    let protection = original.security_summary().unwrap();
    assert!(original.allows_form_filling());
    assert!(!original.allows_assembly() && !original.allows_annotation());
    assert!(!protection.owner);
    assert!(
        editor
            .apply(
                0,
                vec![Action::Rotate {
                    page_id: 1,
                    degrees: 90
                }]
            )
            .is_err()
    );
    assert_eq!(editor.revision, 0);

    let mut previous = LOCKED_FORM.to_vec();
    for (index, value) in ["First protected revision", "Second protected revision"]
        .into_iter()
        .enumerate()
    {
        let revision = index as u64;
        editor
            .apply(
                revision,
                vec![Action::Field {
                    name: "Contact".into(),
                    value: FormInput::Text(value.into()),
                }],
            )
            .unwrap();
        let bytes = editor.engine.save_bytes(editor.document).unwrap();
        assert!(bytes.starts_with(&previous));
        assert!(bytes.len() > previous.len());
        editor.engine.check_save(editor.document, &bytes).unwrap();

        let key = SnapshotKey {
            id: Uuid::nil(),
            snapshot_id: Uuid::from_u128(index as u128 + 1),
            revision: revision + 1,
        };
        editor.snapshot = Some(Snapshot {
            id: key.snapshot_id,
            revision: key.revision,
            bytes: bytes.clone(),
        });
        editor.mark_saved(key).unwrap();
        assert!(Editor::open("Order.pdf".into(), &bytes, Some("wrong-password")).is_err());
        assert!(Editor::open("Order.pdf".into(), &bytes, None).is_err());
        let reopened = Editor::open("Order.pdf".into(), &bytes, Some("open-order")).unwrap();
        let document = reopened.engine.get(reopened.document).unwrap();
        assert_eq!(document.security_summary().unwrap(), protection);
        assert_eq!(
            document
                .form
                .iter()
                .find(|field| field.name == "Contact")
                .unwrap()
                .value,
            [value]
        );
        previous = (*bytes).clone();
    }
}
