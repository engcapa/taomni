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

    async fn return_attachment(&self, opened_in_child: bool) -> Version {
        let (child, mut version, original) = self.move_attachment().await;
        let child_preview = if opened_in_child {
            let preview = self
                .owner
                .reopen_mail(&child, &version, &self.plugins)
                .unwrap();
            version.generation = preview.generation;
            Some(preview)
        } else {
            None
        };
        let moving = self
            .owner
            .prepare_return(
                &child,
                &self.lease,
                vec![version.clone()],
                version.id.clone(),
            )
            .unwrap();
        assert!(
            self.owner
                .reopen_mail(&self.lease, &version, &self.plugins)
                .is_err()
        );
        let group = self
            .owner
            .accept_return(&self.lease, &moving.notice)
            .unwrap();
        moving.wait().await.unwrap();
        let [doc] = group.documents.as_slice() else {
            panic!("expected one returned attachment")
        };
        assert_eq!(doc.id, original.id);
        assert_eq!(doc.source, MAIL);
        assert_eq!(doc.read_only_reason.as_deref(), Some(MAIL.as_str()));
        assert!(doc.generation > version.generation);
        assert!(self.owner.snapshot(&self.lease).unwrap().is_empty());
        assert_eq!(self.owner.pending(&self.lease).unwrap(), group.documents);
        assert!(self.owner.pending(&child).unwrap().is_empty());
        assert!(self.owner.snapshot(&child).unwrap().is_empty());
        if let Some(preview) = child_preview {
            assert!(self.registry.lookup(&preview.token).is_none());
            assert_eq!(
                self.request(&child, &preview.url).await.0,
                StatusCode::FORBIDDEN
            );
        }
        let returned = Version {
            id: doc.id.clone(),
            generation: doc.generation,
        };
        assert!(
            self.owner
                .reopen_mail(&child, &returned, &self.plugins)
                .is_err()
        );
        assert!(
            self.owner
                .reopen_mail(&self.lease, &version, &self.plugins)
                .is_err()
        );
        self.owner.detach(&child);
        assert!(is_owned_temp(Path::new(&self.file)));
        returned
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

#[tokio::test]
async fn returned_mail_needs_an_explicit_reopen_in_the_receiving_main_window() {
    for opened_in_child in [false, true] {
        let f = Fixture::new();
        let returned = f.return_attachment(opened_in_child).await;
        let stale = Lease {
            label: "main".into(),
            instance: "prior-instance".into(),
        };
        assert!(f.owner.reopen_mail(&stale, &returned, &f.plugins).is_err());
        assert!(
            f.owner
                .reopen_pending(&f.lease, &returned, "ordinary")
                .is_err()
        );
        assert!(
            f.owner
                .reload(&f.lease, &returned.id, returned.generation)
                .is_err()
        );
        assert!(f.owner.snapshot(&f.lease).unwrap().is_empty());
        let preview = f
            .owner
            .reopen_mail(&f.lease, &returned, &f.plugins)
            .unwrap();
        assert_eq!(preview.id, returned.id);
        assert!(preview.generation > returned.generation);
        assert_eq!(preview.read_only_reason.as_deref(), Some(MAIL.as_str()));
        assert!(!preview.allow_scripts);
        assert!(f.owner.pending(&f.lease).unwrap().is_empty());
        assert_eq!(f.owner.snapshot(&f.lease).unwrap(), vec![preview.clone()]);
        let (code, body) = f.request(&f.lease, &preview.url).await;
        assert_eq!(code, StatusCode::OK);
        assert!(body.contains("Private attachment body"));
        assert!(
            f.owner
                .reopen_mail(&f.lease, &returned, &f.plugins)
                .is_err()
        );
        let live = Version {
            id: preview.id.clone(),
            generation: preview.generation,
        };
        assert!(f.owner.reopen_mail(&f.lease, &live, &f.plugins).is_err());
        assert!(f.ask("new-request", || None).is_err());
        assert_eq!(f.access().scope, None);
        f.owner
            .close(&f.lease, &preview.id, preview.generation)
            .unwrap();
        assert!(!f.access().active);
        assert!(f.registry.lookup(&preview.token).is_none());
        assert!(!Path::new(&f.file).parent().unwrap().exists());
    }
}

#[tokio::test]
async fn a_returned_mail_card_cannot_outlive_its_file_permission_instance_or_active_module() {
    for edge in ["revoke", "replace", "window", "vault", "disable"] {
        let f = Fixture::new();
        let returned = f.return_attachment(true).await;
        let mut lease = f.lease.clone();
        match edge {
            "revoke" => f.revoke(),
            "replace" => fs::write(&f.file, "<p>Changed attachment body</p>").unwrap(),
            "window" => {
                f.owner.detach(&f.lease);
                lease = f.owner.attach("main").unwrap();
                assert_ne!(lease.instance, f.lease.instance);
            }
            "vault" => {
                f.owner.suspend_for_vault();
                f.owner.resume_after_unlock();
            }
            "disable" => {
                f.plugins.set_enabled("mail", false).unwrap();
                f.plugins.set_enabled("mail", true).unwrap();
            }
            _ => unreachable!(),
        }
        assert!(
            f.owner.reopen_mail(&lease, &returned, &f.plugins).is_err(),
            "{edge}"
        );
        if edge != "replace" {
            assert!(!Path::new(&f.file).parent().unwrap().exists(), "{edge}");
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
