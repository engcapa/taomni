use super::*;
use crate::viewer::local_html::protocol::serve_async;
use tauri::http::{Request, StatusCode};

impl Fixture {
    async fn move_attachment(&self) -> (Lease, Version, Preview) {
        self.owner.apply_policy(1, true).unwrap();
        let original = self.open(Allow::Once);
        let plan = self
            .owner
            .prepare_detach(
                &self.lease,
                vec![Version {
                    id: original.id.clone(),
                    generation: original.generation,
                }],
                original.id.clone(),
            )
            .unwrap();
        let target = self.owner.attach(&plan.label).unwrap();
        let group = self.owner.receive_detach(&target).unwrap();
        plan.wait().await.unwrap();
        let [doc] = group.documents.as_slice() else {
            panic!("one attachment expected")
        };
        assert_eq!(doc.source, MAIL);
        assert_eq!(doc.id, original.id);
        assert_eq!(doc.read_only_reason.as_deref(), Some("mail-attachment"));
        let version = Version {
            id: doc.id.clone(),
            generation: doc.generation,
        };
        assert!(self.registry.lookup(&original.token).is_none());
        assert!(self.owner.snapshot(&target).unwrap().is_empty());
        (target, version, original)
    }

    async fn request(&self, target: &Lease, url: &str) -> (StatusCode, String) {
        let request = Request::builder().uri(url).body(Vec::new()).unwrap();
        let response = serve_async(request, Some(target.label.clone()), |token| {
            self.registry.lookup(token)
        })
        .await;
        (
            response.status(),
            String::from_utf8_lossy(response.body()).into_owned(),
        )
    }
}

#[tokio::test]
async fn one_approval_follows_only_the_original_document_and_only_the_receiving_lease() {
    let f = Fixture::new();
    let (child, pending, original) = f.move_attachment().await;
    assert!(
        f.owner
            .reopen_pending(&child, &pending, "ordinary")
            .is_err()
    );
    assert!(f.owner.reopen_mail(&f.lease, &pending, &f.plugins).is_err());
    let preview = f.owner.reopen_mail(&child, &pending, &f.plugins).unwrap();
    assert_eq!(preview.id, original.id);
    assert_ne!(preview.token, original.token);
    assert!(preview.generation > pending.generation);
    assert!(!preview.allow_scripts);
    assert!(f.owner.reopen_mail(&child, &pending, &f.plugins).is_err());
    assert_eq!(
        f.request(&f.lease, &preview.url).await.0,
        StatusCode::FORBIDDEN
    );
    let (code, body) = f.request(&child, &preview.url).await;
    assert_eq!(code, StatusCode::OK);
    assert!(body.contains("Private attachment body"));
    let adjacent = format!("{}/other.css", preview.url.rsplit_once('/').unwrap().0);
    assert_ne!(f.request(&child, &adjacent).await.0, StatusCode::OK);
    assert!(f.ask("separate", || None).is_err());
    assert_eq!(f.access().scope, None);
    f.revoke();
    assert_eq!(
        f.request(&child, &preview.url).await.0,
        StatusCode::FORBIDDEN
    );
    assert!(f.owner.snapshot(&child).unwrap().is_empty());
    assert!(f.owner.pending(&child).unwrap().is_empty());
    assert!(!Path::new(&f.file).exists());
}

#[tokio::test]
async fn a_moved_reference_cannot_survive_revocation_replacement_lock_or_disable() {
    for edge in ["revoke", "replace", "vault", "disable"] {
        let f = Fixture::new();
        let (child, pending, _) = f.move_attachment().await;
        match edge {
            "revoke" => f.revoke(),
            "replace" => fs::write(&f.file, "<p>replacement</p>").unwrap(),
            "vault" => {
                f.owner.suspend_for_vault();
                f.owner.resume_after_unlock();
            }
            "disable" => {
                f.plugins.set_enabled("mail", false).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            f.owner.reopen_mail(&child, &pending, &f.plugins).is_err(),
            "{edge}"
        );
        if edge != "replace" {
            assert!(!Path::new(&f.file).exists(), "{edge}");
        }
    }
}

#[test]
fn a_public_selection_cannot_mint_a_mail_grant() {
    let f = Fixture::new();
    assert!(
        f.owner
            .grant(
                &f.lease,
                Selection {
                    path: &f.file,
                    source: MAIL,
                    read_only_reason: Some("mail-attachment"),
                    request_id: "unknown",
                }
            )
            .is_err()
    );
    assert!(!f.access().active);
}
