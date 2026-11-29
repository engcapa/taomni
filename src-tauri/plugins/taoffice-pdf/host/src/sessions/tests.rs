use super::*;
use crate::edits::FormInput;

const ORDER_FORM: &[u8] =
    include_bytes!("../../../../../../qa-ui-auto-tests/fixtures/taoffice/order-form.pdf");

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
