use super::*;
use crate::plugin::{ModuleManifest, verify::test_support::verified_package};
use crate::viewer::{
    MailDelivery, create_temp, is_owned_temp,
    local_html::{
        owner::{Offline, Opened, Preview, Version, open::OpenIntent},
        service::Registry,
    },
    release_temp,
};
use std::{cell::Cell, fs, sync::Arc};

mod handoff;

struct Fixture {
    directory: tempfile::TempDir,
    plugins: PluginRegistry,
    registry: Arc<Registry<Offline>>,
    owner: Arc<Owner>,
    lease: Lease,
    file: String,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let registry = Arc::new(Registry::default());
        let owner = Arc::new(Owner::new(&registry, "app-one"));
        let plugins = PluginRegistry::new(directory.path().join("plugins"))
            .with_module_cleanup(MailCleanup::new(&owner));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../../../../plugins/mail/module.json")).unwrap();
        plugins
            .install_verified(&verified_package(&manifest))
            .unwrap();
        plugins.set_enabled("mail", true).unwrap();
        let lease = owner.attach("main").unwrap();
        let file = MailDelivery::reserve("private-name.html").unwrap();
        let path = Path::new(&file.path);
        let writing = MailDelivery::begin(path).unwrap().unwrap();
        let bytes = b"<p>Private attachment body</p>";
        fs::write(path, bytes).unwrap();
        writing.finish(path, bytes.len()).unwrap();
        Self {
            directory,
            registry,
            owner,
            lease,
            plugins,
            file: file.path,
        }
    }

    fn data(&self) -> &Path {
        self.directory.path()
    }

    fn req<'a>(&'a self, id: &'a str) -> MailRequest<'a> {
        MailRequest {
            target: &self.lease,
            caller: "main",
            path: &self.file,
            request_id: id,
        }
    }

    fn ask(&self, id: &str, decide: impl FnOnce() -> Option<Allow>) -> Result<LocalGrantSummary> {
        self.owner.mail_grant(
            self.data(),
            &self.plugins,
            self.req(id),
            || true,
            |_| decide(),
        )
    }

    fn access(&self) -> Permission {
        self.owner
            .mail_permission(self.data(), &self.lease)
            .unwrap()
    }

    fn revoke(&self) {
        self.owner
            .revoke_mail(self.data(), &self.lease, &self.access().revision)
            .unwrap();
    }

    fn open(&self, scope: Allow) -> Preview {
        let grant = self.ask("review", || Some(scope)).unwrap();
        assert_eq!(grant.owner_window, "main");
        assert_eq!(grant.read_only_reason.as_deref(), Some("mail-attachment"));
        let Opened::Opened { preview } = self
            .owner
            .open(&self.lease, &grant.grant_id, "review")
            .unwrap()
        else {
            panic!("expected first Mail preview");
        };
        assert_eq!(preview.source, MAIL);
        assert!(!preview.allow_scripts);
        preview
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = release_temp(&self.file);
    }
}

#[test]
fn deny_cancel_duplicate_and_only_once_never_create_a_reusable_decision() {
    let f = Fixture::new();
    assert!(f.ask("deny", || None).is_err());
    assert!(f.ask("deny", || panic!("replayed denial")).is_err());
    assert!(!f.access().active);
    let grant = f
        .ask("allow", || {
            assert!(f.access().pending);
            assert!(f.ask("allow", || panic!("duplicate")).is_err());
            assert!(f.ask("parallel", || panic!("parallel review")).is_err());
            Some(Allow::Once)
        })
        .unwrap();
    assert!(f.access().active);
    assert!(f.ask("allow", || panic!("replayed grant")).is_err());
    assert!(
        f.owner
            .open(&f.lease, &grant.grant_id, "different")
            .is_err()
    );
    assert!(f.owner.open(&f.lease, &grant.grant_id, "allow").is_ok());
    assert!(f.owner.open(&f.lease, &grant.grant_id, "allow").is_err());
    assert!(f.ask("later", || None).is_err());
    assert_eq!(f.access().scope, None);
    assert!(!f.data().join(".mail-html-permission-v1.key").exists());
    f.revoke();
    assert!(!f.access().active);
    assert!(!is_owned_temp(Path::new(&f.file)));
}

#[test]
fn only_persistent_consent_carries_across_a_new_core_instance_of_the_same_profile() {
    for scope in [Allow::Session, Allow::Persistent] {
        let f = Fixture::new();
        let old = f.data().join("browser/module-authority/private");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("module-grants-v1.sealed"), b"unrelated").unwrap();
        assert_eq!(f.access().scope, None);
        let grant = f.ask("a", || Some(scope)).unwrap();
        assert_eq!(f.access().scope, Some(scope));
        let next = f.ask("b", || panic!("already approved")).unwrap();
        assert_ne!(next.grant_id, grant.grant_id);
        let other = Owner::new(&f.registry, "app-one");
        let lease = other.attach("main").unwrap();
        let status = other.mail_permission(f.data(), &lease).unwrap();
        let persisted = (scope == Allow::Persistent).then_some(scope);
        assert_eq!(status.scope, persisted);
        assert!(!status.pending && !status.active);
        let status_json = serde_json::to_string(&f.access()).unwrap();
        for private in [
            "private-name",
            "Private attachment",
            &grant.grant_id,
            &f.file,
        ] {
            assert!(!status_json.contains(private));
        }
        let restored = Owner::new(&f.registry, "restored");
        let restored_lease = restored.attach("main").unwrap();
        assert_eq!(
            restored
                .mail_permission(f.data(), &restored_lease)
                .unwrap()
                .scope,
            None
        );
        f.revoke();
        assert_eq!(f.access().scope, None);
        assert_eq!(other.mail_permission(f.data(), &lease).unwrap().scope, None);
        assert!(f.owner.open(&f.lease, &grant.grant_id, "a").is_err());
        assert!(f.owner.open(&f.lease, &next.grant_id, "b").is_err());
        assert!(f.ask("c", || None).is_err());
        assert_eq!(
            fs::read(old.join("module-grants-v1.sealed")).unwrap(),
            b"unrelated"
        );
    }
}

#[test]
fn neither_a_generic_temp_nor_a_registered_path_without_a_signed_mail_actor_can_prompt() {
    let f = Fixture::new();
    let unknown = create_temp("other.html", b"<b>other provider</b>").unwrap();
    let wrong = f.owner.attach("html-preview-other").unwrap();
    for request in [
        MailRequest {
            path: &unknown.path,
            ..f.req("temp")
        },
        MailRequest {
            caller: "plugin-other",
            ..f.req("other")
        },
        MailRequest {
            caller: "plugin-mail",
            ..f.req("label-only")
        },
        MailRequest {
            target: &wrong,
            ..f.req("child")
        },
        f.req(""),
        f.req("control\u{0}"),
    ] {
        assert!(
            f.owner
                .mail_grant(
                    f.data(),
                    &f.plugins,
                    request,
                    || true,
                    |_| panic!("untrusted")
                )
                .is_err()
        );
    }
    release_temp(&unknown.path).unwrap();
    f.plugins.set_enabled("mail", false).unwrap();
    assert!(f.ask("disabled", || panic!("inactive")).is_err());
    assert!(f.owner.mail_permission(f.data(), &wrong).is_err());
    assert!(
        f.owner
            .revoke_mail(f.data(), &wrong, &f.access().revision)
            .is_err()
    );
    assert!(!f.access().active);
}

#[test]
fn revoke_after_consumption_invalidates_in_flight_open_and_live_tokens_without_touching_other_files()
 {
    let f = Fixture::new();
    let original = f.open(Allow::Session);
    let late = f.ask("new", || panic!("session")).unwrap();
    let in_flight = f.owner.consume(&f.lease, &late.grant_id, "new").unwrap();
    let local = f.data().join("other.htm");
    fs::write(&local, "<p>Other</p>").unwrap();
    let grant = f
        .owner
        .grant(
            &f.lease,
            Selection {
                path: local.to_str().unwrap(),
                source: LocalSource::Local,
                read_only_reason: None,
                request_id: "local",
            },
        )
        .unwrap();
    f.revoke();
    assert!(f.registry.lookup(&original.token).is_none());
    assert!(
        f.owner
            .publish(&f.lease, in_flight, OpenIntent::Open)
            .is_err()
    );
    assert!(f.owner.snapshot(&f.lease).unwrap().is_empty());
    assert!(f.owner.open(&f.lease, &grant.grant_id, "local").is_ok());
    assert!(local.is_file());
}

#[test]
fn mail_never_inherits_a_local_script_opt_in() {
    let f = Fixture::new();
    f.owner.apply_policy(1, true).unwrap();
    let original = f.open(Allow::Once);
    let reloaded = f
        .owner
        .reload(&f.lease, &original.id, original.generation)
        .unwrap();
    assert!(!reloaded.allow_scripts);
    assert_ne!(original.token, reloaded.token);
    fs::write(&f.file, "<script>changed()</script>").unwrap();
    assert!(
        f.owner
            .reload(&f.lease, &reloaded.id, reloaded.generation)
            .is_err()
    );
}

#[test]
fn approval_loses_to_expiry_revocation_replacement_lock_and_same_version_reactivation() {
    for edge in [
        "expire",
        "revoke",
        "file",
        "lock",
        "source",
        "target",
        "activation",
    ] {
        let f = Fixture::new();
        let alive = Cell::new(true);
        let outcome = f.owner.mail_grant(
            f.data(),
            &f.plugins,
            f.req("first"),
            || alive.get(),
            |can_prompt| {
                assert!(can_prompt());
                match edge {
                    "expire" => {
                        f.owner.lifecycle().mail.pending.as_mut().unwrap().1 = Instant::now()
                    }
                    "revoke" => f.revoke(),
                    "file" => fs::write(&f.file, "<p>changed</p>").unwrap(),
                    "lock" => {
                        f.owner.suspend_for_vault();
                        f.owner.resume_after_unlock();
                    }
                    "source" => alive.set(false),
                    "target" => {
                        f.owner.detach(&f.lease);
                        f.owner.attach("main").unwrap();
                    }
                    "activation" => {
                        f.plugins.set_enabled("mail", false).unwrap();
                        f.plugins.set_enabled("mail", true).unwrap();
                    }
                    _ => unreachable!(),
                }
                assert!(!can_prompt(), "{edge}");
                Some(Allow::Persistent)
            },
        );
        assert!(outcome.is_err(), "{edge}");
        let lease = f.owner.attach("main").unwrap();
        let status = f.owner.mail_permission(f.data(), &lease).unwrap();
        assert!(
            !status.pending && !status.active && status.scope.is_none(),
            "{edge}"
        );
        assert!(
            !f.data().join(".mail-html-permission-v1.sealed").exists(),
            "{edge}"
        );
    }
}

#[test]
fn mail_wakeups_are_shared_by_windows_and_cover_explicit_and_module_revocation() {
    let f = Fixture::new();
    let mut a = f.owner.watch_mail();
    let mut b = f.owner.watch_mail();
    assert!(!a.has_changed().unwrap());
    f.open(Allow::Session);
    for observer in [&mut a, &mut b] {
        assert!(observer.has_changed().unwrap());
        observer.borrow_and_update();
    }
    f.revoke();
    for observer in [&mut a, &mut b] {
        assert!(observer.has_changed().unwrap());
        observer.borrow_and_update();
    }
    drop(a);
    f.plugins.set_enabled("mail", false).unwrap();
    assert!(b.has_changed().unwrap());
    drop(f);
    assert!(b.has_changed().is_err());
}

#[test]
fn disabling_mail_cancels_a_pending_move_and_removes_live_and_unclaimed_documents() {
    let f = Fixture::new();
    let original = f.open(Allow::Session);
    let stale = f.access();
    let plan = f
        .owner
        .prepare_detach(
            &f.lease,
            vec![Version {
                id: original.id.clone(),
                generation: original.generation,
            }],
            original.id,
        )
        .unwrap();
    assert!(f.owner.permits_detached_window(&plan.label));
    f.plugins.set_enabled("mail", false).unwrap();
    assert!(!f.owner.permits_detached_window(&plan.label));
    assert!(f.owner.snapshot(&f.lease).unwrap().is_empty());
    assert!(f.registry.lookup(&original.token).is_none());
    assert!(
        f.owner
            .revoke_mail(f.data(), &f.lease, &stale.revision)
            .is_err()
    );
    assert_eq!(f.access().scope, None);
    assert!(!Path::new(&f.file).exists());
}
