//! The issuer is the original main shell with an active writer subscription.
//! Labels alone, plugin renderers and matching task/project text are not proof.
use super::*;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Owner {
    pub binding: Binding,
    pub intent: Intent,
    pub epoch: u64,
    pub renderer: u64,
}

impl Owner {
    pub(super) fn capture(
        service: &OrchestrationService,
        label: &str,
        renderer: u64,
        binding: Binding,
    ) -> Result<Self> {
        if label != "main"
            || !service.is_primary_writer()
            || service.is_read_only()
            || binding.generation != service.generation()
            || !valid_id(&binding.operation)
            || !binding
                .subscription_id
                .strip_prefix("sub-")
                .is_some_and(|id| {
                    Uuid::parse_str(id)
                        .is_ok_and(|u| u.get_version_num() == 4 && u.simple().to_string() == id)
                })
        {
            return Err(denied());
        }
        let epoch = service.capture_request_epoch(COMMAND)?;
        service.with_owner_subscription(&binding.subscription_id, || Ok(()))?;
        Ok(Self {
            binding,
            intent: Intent::Enable,
            epoch,
            renderer,
        })
    }
}

pub(super) fn local_shell(url: &tauri::Url, dev: bool, windows: bool) -> bool {
    if !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.path(), "/" | "/index.html")
    {
        return false;
    }
    match (url.scheme(), url.host_str(), url.port()) {
        ("tauri", Some("localhost"), None) => !windows,
        ("http" | "https", Some("tauri.localhost"), None) => windows,
        ("http", Some("localhost"), Some(1980)) => dev,
        _ => false,
    }
}

pub(super) enum Window {
    Main(tauri::AppHandle),
    #[cfg(test)]
    Fixture(std::sync::atomic::AtomicU64),
}

impl Window {
    pub(super) fn check_document(&self) -> Result<()> {
        use tauri::Manager as _;
        match self {
            Self::Main(app)
                if app
                    .get_webview_window("main")
                    .and_then(|w| w.url().ok())
                    .is_some_and(|url| local_shell(&url, tauri::is_dev(), cfg!(windows))) =>
            {
                Ok(())
            }
            #[cfg(test)]
            Self::Fixture(_) => Ok(()),
            _ => Err(denied()),
        }
    }

    fn current(&self, generation: u64) -> bool {
        match self {
            Self::Main(app) => {
                crate::webview_recovery::renderer_is_current(app, "main", Some(generation))
            }
            #[cfg(test)]
            Self::Fixture(v) => v.load(std::sync::atomic::Ordering::Acquire) == generation,
        }
    }

    pub(super) fn publish<T>(&self, generation: u64, f: impl FnOnce() -> Result<T>) -> Result<T> {
        match self {
            Self::Main(app) => {
                let mut written = None;
                crate::webview_recovery::register_output(app, "main", Some(generation), || {
                    written = Some(f());
                    Ok(())
                })
                .map_err(|_| denied())?;
                written.ok_or_else(denied)?
            }
            #[cfg(test)]
            Self::Fixture(_) if self.current(generation) => f(),
            #[cfg(test)]
            Self::Fixture(_) => Err(denied()),
        }
    }

    pub(super) fn invalidate(&self, module: Target) {
        use tauri::Emitter as _;
        match self {
            Self::Main(app) => {
                // This is an invalidation, never proof of a successful action.
                let _ = app.emit("plugin-registry-changed", json!({"slug":module.slug()}));
            }
            #[cfg(test)]
            Self::Fixture(_) => (),
        }
    }
}

pub(super) struct Client {
    pub service: Arc<OrchestrationService>,
    pub registry: Arc<PluginRegistry>,
    pub owner: Owner,
    pub window: Window,
}

impl Client {
    pub(super) fn valid(&self) -> Result<()> {
        verify_live_mutation(&self.service, COMMAND, self.owner.epoch)?;
        if !self.service.is_primary_writer()
            || self.service.is_read_only()
            || self.service.generation() != self.owner.binding.generation
            || !self.window.current(self.owner.renderer)
            || !self
                .service
                .live_plugin_registry()
                .is_some_and(|live| Arc::ptr_eq(&live, &self.registry))
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn live(&self) -> bool {
        self.valid().is_ok()
            && self
                .service
                .with_owner_subscription(&self.owner.binding.subscription_id, || Ok(()))
                .is_ok()
    }

    pub(super) fn owned<T>(&self, f: impl FnOnce(&mut Pending) -> Result<T>) -> Result<T> {
        let _gate = self.service.authority_guard(COMMAND, self.owner.epoch)?;
        self.service
            .with_owner_activation(&self.owner.binding.subscription_id, |pending| {
                self.valid()?;
                f(pending)
            })
    }
}
