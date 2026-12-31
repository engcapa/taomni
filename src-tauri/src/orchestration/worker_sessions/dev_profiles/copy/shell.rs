//! A saved profile is a durable local edit. Capture a trusted application
//! document *before* scheduling work and fence publication against its exit.
use super::*;
use crate::{
    vault::{Vault, VaultStateKind},
    webview_recovery,
};
use tauri::Manager as _;

pub(super) enum Surface {
    Main(tauri::AppHandle, Arc<Vault>),
    #[cfg(test)]
    Test {
        current: u64,
        unlocked: bool,
    },
}

pub(super) struct Shell {
    pub generation: u64,
    pub surface: Surface,
}

pub(crate) struct Call {
    epoch: u64,
    shell: Shell,
    request: Request,
}

pub(super) fn local(url: &tauri::Url, development: bool) -> bool {
    url.username().is_empty()
        && url.password().is_none()
        && url.host_str() == Some("localhost")
        && matches!(url.path(), "/" | "/index.html")
        && ((url.scheme() == "tauri" && url.port().is_none())
            || (development && url.scheme() == "http" && url.port() == Some(1980)))
}

pub(crate) fn capture_request(
    service: &Arc<OrchestrationService>,
    window: &tauri::WebviewWindow,
    vault: Arc<Vault>,
    request: Request,
) -> Result<Call> {
    let epoch = capture(service, window.label())?;
    let app = window.app_handle().clone();
    let generation = webview_recovery::output_generation(&app, "main").ok_or_else(denied)?;
    if !window.url().is_ok_and(|url| local(&url, tauri::is_dev()))
        || !webview_recovery::renderer_is_current(&app, "main", Some(generation))
    {
        return Err(denied());
    }
    Ok(Call {
        epoch,
        request,
        shell: Shell {
            generation,
            surface: Surface::Main(app, vault),
        },
    })
}

impl Call {
    // Never make a main-thread WebView query while holding the editor DB.
    pub(crate) fn recheck_document(&self) -> Result<()> {
        match &self.shell.surface {
            Surface::Main(app, _)
                if app
                    .get_webview_window("main")
                    .and_then(|w| w.url().ok())
                    .is_some_and(|url| local(&url, tauri::is_dev())) =>
            {
                self.shell.valid()
            }
            _ => Err(denied()),
        }
    }

    pub(crate) fn execute(
        self,
        service: &Arc<OrchestrationService>,
        main: &Connection,
    ) -> Result<Value> {
        self.request.apply(service, self.epoch, main, &self.shell)
    }
}

impl Shell {
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn valid(&self) -> Result<()> {
        let valid = match &self.surface {
            Surface::Main(app, vault) => {
                webview_recovery::renderer_is_current(app, "main", Some(self.generation))
                    && vault
                        .status()
                        .is_ok_and(|s| s.state == VaultStateKind::Unlocked)
            }
            #[cfg(test)]
            Surface::Test { current, unlocked } => *current == self.generation && *unlocked,
        };
        if !valid {
            return Err(denied());
        }
        Ok(())
    }

    // The caller also holds the original Vault epoch and subscription.
    // No WebView calls or other service locks while inside this fence.
    pub(super) fn publish<T>(&self, deliver: impl FnOnce() -> Result<T>) -> Result<T> {
        match &self.surface {
            Surface::Main(app, _) => {
                let mut published = None;
                webview_recovery::register_output(app, "main", Some(self.generation), || {
                    published = Some(deliver());
                    Ok(())
                })
                .map_err(|_| denied())?;
                published.ok_or_else(denied)?
            }
            #[cfg(test)]
            Surface::Test { .. } => {
                self.valid()?;
                deliver()
            }
        }
    }
}
