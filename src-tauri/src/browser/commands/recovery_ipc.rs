//! Recovery is an action on an original failed navigation, not an IPC for
//! launching a URL supplied by a renderer. Owned HTTPS GETs still undergo
//! normal validation by the external browser. No browser state is exported.
use super::*;
use crate::browser::{policy::validate_web_url, service::Inner, session::TabState, session_ops};
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FailedSubject {
    pub(super) lease_id: String,
    pub(super) epoch: u64,
    pub(super) tab_id: String,
    pub(super) nav_id: u64,
}
impl FailedSubject {
    pub(super) fn tab<'a>(
        &self,
        caller: &str,
        inner: &'a Inner,
    ) -> Result<&'a TabState, BrowserError> {
        let lease =
            session_ops::validate_lease(&inner.session, caller, &self.lease_id, self.epoch)?;
        let (g, t) = session_ops::locate_owned_tab(inner, &lease.group_id, &self.tab_id)?;
        session_ops::ensure_unlocked(inner, &self.tab_id)?;
        session_ops::require_route(inner)?;
        let group = &inner.session.groups[g];
        let tab = &group.tabs[t];
        if inner.down
            || inner.exiting
            || inner.closing_windows.contains(caller)
            || group.active_tab_id.as_deref() != Some(self.tab_id.as_str())
            || tab.nav_id != self.nav_id
            || tab.kind != TabKind::Web
            || tab.phase != TabPhase::Failed
        {
            return Err(stale("failed-navigation"));
        }
        Ok(tab)
    }
}
fn external_target(tab: &TabState) -> Result<url::Url, BrowserError> {
    let denied = || policy("system-recovery-unavailable");
    let error = tab.error.as_ref().ok_or_else(denied)?;
    if !matches!(error.code, ErrorCode::TlsFailed | ErrorCode::Timeout)
        && !(error.code == ErrorCode::Unavailable && error.detail_id.as_deref() == Some("network"))
    {
        return Err(denied());
    }
    let retry = tab.retry_target().ok_or_else(denied)?;
    if !retry.replayable
        || retry.method.as_deref() != Some("GET")
        || tab.pending_url.as_deref() != Some(retry.url.as_str())
    {
        return Err(denied());
    }
    let url = validate_web_url(&retry.url)?;
    if error.code == ErrorCode::TlsFailed && url.scheme() != "https" {
        return Err(denied());
    }
    Ok(url)
}

#[tauri::command]
pub async fn browser_open_failed_system(
    app: AppHandle,
    window: WebviewWindow,
    subject: FailedSubject,
) -> Result<(), BrowserError> {
    let owner = browser_mount_window(&app, &window)?;
    run(app, move |app, state| {
        let rt = &state.core.browser;
        rt.sync_generation();
        let _switch = rt.proxy_transition();
        let service = rt.service_for(&owner)?;
        let inner = service.lock();
        if service.paths.remote_browser() {
            return Err(policy("failed-navigation"));
        }
        let url = external_target(subject.tab(&owner, &inner)?)?;
        // Authorization and dispatch form one action. The opener uses the
        // platform default; nothing changes engine trust or imports cookies.
        crate::filebrowser::open_external_url(app.clone(), url.into())
            .map_err(|_| BrowserError::unavailable("external-browser"))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_the_failed_known_get_can_leave_the_app() {
        let mut t = TabState::web(
            Some("https://new.example/a".into()),
            "".into(),
            TabPhase::Failed,
            false,
            1.,
        );
        t.error = Some(BrowserError::new(ErrorCode::TlsFailed, false));
        t.committed_url = Some("https://old.example".into());
        t.committed_method_known = true;
        assert!(external_target(&t).is_err());
        t.nav_method_known = true;
        assert_eq!(external_target(&t).unwrap().host_str(), Some("new.example"));
        t.nav_method = Some("POST".into());
        assert!(external_target(&t).is_err());
        t.nav_method = None;
        t.pending_url = None;
        assert!(external_target(&t).is_err());
        t.pending_url = Some("http://new.example/a".into());
        assert!(external_target(&t).is_err());
        t.pending_url = Some("https://new.example/a".into());
        for code in [
            ErrorCode::ProxyFailed,
            ErrorCode::PolicyDenied,
            ErrorCode::Unsupported,
        ] {
            t.error = Some(BrowserError::new(code, true));
            assert!(external_target(&t).is_err());
        }
    }
}
