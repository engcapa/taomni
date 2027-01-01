//! Only explicitly enabled signed renderers. No document session,
//! binary transfer, renderer load or host may be drained by this operation.
use super::*;
use taomni_profile_locks::{PluginDataLease, PluginSlug};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Eligibility {
    Available,
    ExclusiveRequired,
    AlreadyUsed,
    Busy,
}

// Slots live only for this process. The same table defines admission and
// sticky use, so a new Target cannot silently bypass its access marker.
const RENDERERS: [Target; 5] = [
    Target::Image,
    Target::Word,
    Target::Ppt,
    Target::Visio,
    Target::Pdf,
];

impl Target {
    pub(super) fn supports_disable(self) -> bool {
        RENDERERS.contains(&self)
    }

    pub(crate) fn editor_disable(self) -> bool {
        matches!(self, Self::Word | Self::Ppt | Self::Visio)
    }
}

impl Proof {
    pub(super) fn authorizes_disable(&self, checked: &Self) -> bool {
        self.target.supports_disable()
            && self.enabled
            && checked.enabled
            && self.same_source(checked)
            && self.preference == checked.preference
            && self.cache.ptr_eq(&checked.cache)
            && self.cache.upgrade().is_some()
    }

    pub(crate) fn observed_disabled(&self, fresh: &Self) -> bool {
        // A disable retains the original cache object, which is inaccessible
        // through enabled_record. A scan or re-enable would replace that object.
        self.target.supports_disable()
            && self.enabled
            && !fresh.enabled
            && self.same_source(fresh)
            && self.preference != fresh.preference
            && self.cache.ptr_eq(&fresh.cache)
            && fresh.cache.upgrade().is_some()
    }
}

impl PluginRegistry {
    /// Mark even a failed attempt once it could race access. Never depend on
    /// a renderer close notification or the lifetime of an individual tab.
    pub(crate) fn note_renderer_access(&self, slug: &str) {
        if let Some(services) = &self.services
            && let Some(slot) = RENDERERS.iter().position(|target| target.slug() == slug)
        {
            services
                .used_renderers
                .fetch_or(1 << slot, Ordering::SeqCst);
        }
    }

    fn renderer_status(&self, target: Target) -> Eligibility {
        let Some(slot) = RENDERERS.iter().position(|t| *t == target) else {
            return Eligibility::Busy;
        };
        let Some(services) = &self.services else {
            return Eligibility::ExclusiveRequired;
        };
        if !services.exclusive_module_review() {
            return Eligibility::ExclusiveRequired;
        }
        if services.used_renderers.load(Ordering::SeqCst) & (1 << slot) != 0 {
            return Eligibility::AlreadyUsed;
        }
        let slug = target.slug();
        if self.available().is_err()
            || !self
                .root()
                .canonicalize()
                .is_ok_and(|path| path == services.root.path().join("plugins"))
            || !self.hosts.try_lock().is_ok_and(|h| !h.contains_key(slug))
            || !self
                .pending_requests
                .try_lock()
                .is_ok_and(|p| p.keys().all(|(owner, _)| owner != slug))
            || !crate::plugin::transfer::transfer_idle(slug)
        {
            return Eligibility::Busy;
        }
        Eligibility::Available
    }

    /// Rehearse the exclusive data claim under the same lifecycle gate as
    /// publication. An available preview never substitutes for a fresh claim.
    pub(crate) fn disable_eligibility(&self, target: Target) -> Eligibility {
        let Ok(_gate) = self.lifecycle.try_lock() else {
            return Eligibility::Busy;
        };
        let status = self.renderer_status(target);
        if status == Eligibility::Available && IdleRenderer::claim(self, target).is_err() {
            return Eligibility::Busy;
        }
        status
    }
}

pub(super) struct IdleRenderer<'a> {
    registry: &'a PluginRegistry,
    lease: PluginDataLease,
    slug: PluginSlug,
    target: Target,
}

impl<'a> IdleRenderer<'a> {
    pub(super) fn claim(registry: &'a PluginRegistry, target: Target) -> Result<Self> {
        if registry.renderer_status(target) != Eligibility::Available {
            return Err(denied());
        }
        let services = registry.services.as_ref().ok_or_else(denied)?;
        let slug = PluginSlug::parse(target.slug()).map_err(|_| denied())?;
        let lease = PluginDataLease::try_acquire(&services.root, &slug).map_err(|_| denied())?;
        let guard = Self {
            registry,
            lease,
            slug,
            target,
        };
        guard.ensure_current()?;
        Ok(guard)
    }

    // No record lookup here. At publication the registry records write
    // guard is held, fencing any new document reader until after rename.
    pub(super) fn ensure_current(&self) -> Result<()> {
        if self.registry.renderer_status(self.target) != Eligibility::Available
            || !self
                .registry
                .services
                .as_ref()
                .is_some_and(|s| self.lease.is_current_for(&s.root, &self.slug))
        {
            return Err(denied());
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "deactivation_tests.rs"]
mod tests;
