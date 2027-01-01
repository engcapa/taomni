//! The approval belongs to the exact activation of the signed Mail frontend.
//! Re-enabling or replacing even the same version produces a new activation.
use super::{ActivePackage, PackageTrust, PluginRegistry};
use crate::plugin::vault_lifecycle::lock_until;
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};

#[derive(Clone)]
pub(crate) struct MailActor(Arc<PackageTrust>);

impl MailActor {
    pub(crate) fn same_activation(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl PluginRegistry {
    fn mail_package_locked(&self) -> Option<ActivePackage> {
        if self.shutting_down.load(Ordering::Acquire)
            || self.quiescence.load(Ordering::Acquire) != 0
        {
            return None;
        }
        let record = self.enabled_record("mail").ok()?;
        let m = &record.manifest;
        if m.id != "taomni-plugin-mail"
            || m.slug != "mail"
            || !m.permissions.contains("fs.dataDir")
            || !m.commands.contains("mail/attachment-cache")
            || m.entry.frontend.is_none()
        {
            return None;
        }
        self.active_package_locked("mail", &m.version).ok()
    }

    /// Run a short native transition under the same gate as disable,
    /// uninstall and installation. Never hold that gate during a prompt.
    pub(crate) fn with_mail_html<T>(&self, apply: impl FnOnce(MailActor) -> T) -> Option<T> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let package = {
            let _lock = lock_until(&self.lifecycle, deadline, "Mail preview").ok()?;
            self.mail_package_locked()?
        };
        // Authenticate the actual renderer bytes outside the lifecycle lock.
        let trusted = package.verified().ok()?;
        trusted
            .read_file(package.manifest.entry.frontend.as_deref()?)
            .ok()?;
        let _lock = lock_until(&self.lifecycle, deadline, "Mail preview").ok()?;
        let current = self.mail_package_locked()?;
        if !Arc::ptr_eq(&package.trust, &current.trust) || package.manifest != current.manifest {
            return None;
        }
        Some(apply(MailActor(current.trust)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin::{ModuleManifest, verify::test_support::verified_package};

    fn fixture() -> (tempfile::TempDir, PluginRegistry, ModuleManifest) {
        let profile = tempfile::tempdir().unwrap();
        let registry = PluginRegistry::new(profile.path().join("plugins"));
        let manifest: ModuleManifest =
            serde_json::from_str(include_str!("../../../plugins/mail/module.json")).unwrap();
        (profile, registry, manifest)
    }

    #[test]
    fn active_signed_package_and_exact_activation_are_both_required() {
        let (_profile, registry, manifest) = fixture();
        assert!(registry.with_mail_html(|_| ()).is_none());
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled("mail", true).unwrap();
        let before = registry.with_mail_html(|actor| actor).unwrap();
        assert_eq!(
            registry.with_mail_html(|actor| before.same_activation(&actor)),
            Some(true)
        );
        registry.set_enabled("mail", false).unwrap();
        assert!(registry.with_mail_html(|_| ()).is_none());
        registry.set_enabled("mail", true).unwrap();
        assert_eq!(
            registry.with_mail_html(|actor| before.same_activation(&actor)),
            Some(false)
        );
        let script = registry
            .active_directory("mail")
            .unwrap()
            .join(manifest.entry.frontend.unwrap());
        std::fs::write(script, b"modified after activation").unwrap();
        assert!(registry.with_mail_html(|_| ()).is_none());
    }

    #[test]
    fn a_signed_version_cannot_request_an_undeclared_operation() {
        let (_profile, registry, mut manifest) = fixture();
        manifest.commands.remove("mail/attachment-cache");
        registry
            .install_verified(&verified_package(&manifest))
            .unwrap();
        registry.set_enabled("mail", true).unwrap();
        assert!(registry.with_mail_html(|_| ()).is_none());
    }
}
