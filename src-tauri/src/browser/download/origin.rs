//! Immutable native download ownership. No navigation ID is inferred from
//! a current page snapshot. A view owns the lease; events only clone it.
use std::fmt;
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static NEXT: AtomicU64 = AtomicU64::new(1);

struct Binding {
    id: u64,
    driver: u64,
    view: u64,
    tab: String,
    owner: String,
    route_key: String,
    live: AtomicBool,
}

/// A capability minted only by the actual native view at creation, or by
/// the explicit ownership-transfer path. Debug never prints routing data.
#[derive(Clone)]
pub struct NativeDownloadBinding(Arc<Binding>);

impl NativeDownloadBinding {
    pub(crate) fn new(driver: u64, view: u64, tab: &str, owner: &str, route_key: String) -> Self {
        Self(Arc::new(Binding {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            driver,
            view,
            tab: tab.into(),
            owner: owner.into(),
            route_key,
            live: AtomicBool::new(true),
        }))
    }

    pub(crate) fn route_key(route: &crate::browser::network::ResolvedEgress) -> String {
        let scope = if route.is_direct() { "direct" } else { "proxy" };
        format!("{scope}:{}", route.version)
    }

    pub(crate) fn is_live(&self) -> bool {
        self.0.live.load(Ordering::Acquire)
    }

    pub(crate) fn invalidate(&self) {
        self.0.live.store(false, Ordering::Release);
    }

    pub(crate) fn transfer(&self, owner: &str) -> Option<Self> {
        if !self.0.live.swap(false, Ordering::AcqRel) {
            return None;
        }
        Some(Self::new(
            self.0.driver,
            self.0.view,
            &self.0.tab,
            owner,
            self.0.route_key.clone(),
        ))
    }

    pub(crate) fn matches(&self, driver: u64, tab: &str, owner: &str, route_key: &str) -> bool {
        self.is_live()
            && self.0.driver == driver
            && self.0.tab == tab
            && self.0.owner == owner
            && self.0.route_key == route_key
    }

    pub(crate) fn view_id(&self) -> u64 {
        self.0.view
    }
}

impl PartialEq for NativeDownloadBinding {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for NativeDownloadBinding {}
impl Hash for NativeDownloadBinding {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.id.hash(state);
    }
}
impl fmt::Debug for NativeDownloadBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NativeDownloadBinding")
            .field("id", &self.0.id)
            .finish()
    }
}
