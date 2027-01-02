//! Give only a live main shell and its declared Tao Browser child the same
//! ephemeral channel. The visible window label cannot be used as the key.
//! Neither address drafts nor browser page handles are passed through Core.
use super::{AppState, DENIED, SLUG, STALE, WindowLease, live};
use sha2::{Digest, Sha256};
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;

fn key(main: &WindowLease, child: &WindowLease, handoff: Uuid, epoch: u64, digest: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(b"tao-browser/draft/v1");
    for endpoint in [main, child] {
        hash.update(endpoint.ledger.2.get_or_init(Uuid::new_v4).as_bytes());
    }
    hash.update(handoff.as_bytes());
    hash.update(epoch.to_le_bytes());
    hash.update(digest.as_bytes());
    hex::encode(hash.finalize())
}

pub(super) fn pair(
    app: &AppHandle,
    window: &WebviewWindow,
    lease: &WindowLease,
    handoff: Uuid,
) -> Result<String, &'static str> {
    let state = app.state::<AppState>();
    let epoch = live(app, window, &state, lease)?;
    let label = format!("plugin-plugin-drafts-{handoff}");
    if handoff.is_nil() || (window.label() != "main" && window.label() != label) {
        return Err(DENIED);
    }
    let main = app.get_webview_window("main").ok_or(STALE)?;
    let child = app.get_webview_window(&label).ok_or(STALE)?;
    let sender = WindowLease::acquire(&mut main.resources_table());
    let receiver = WindowLease::acquire(&mut child.resources_table());
    if sender.tab.is_some()
        || !receiver
            .tab
            .as_ref()
            .is_some_and(|tab| tab.slug == SLUG && tab.kind == SLUG)
    {
        return Err(DENIED);
    }
    let (_, digest) = state.plugins.browser_package().map_err(|_| DENIED)?;
    if !state.plugins.browser_policy_supported()
        || live(app, &main, &state, &sender)? != epoch
        || live(app, &child, &state, &receiver)? != epoch
        || live(app, window, &state, lease)? != epoch
    {
        return Err(STALE);
    }
    Ok(key(&sender, &receiver, handoff, epoch, &digest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_a_draft_never_reuses_a_reloaded_owner_or_pre_lock_channel() {
        let mut table = tauri::ResourceTable::default();
        let main = WindowLease::acquire(&mut table);
        let loaded = WindowLease::acquire(&mut table);
        let child = WindowLease::acquire(&mut tauri::ResourceTable::default());
        let other = WindowLease::acquire(&mut tauri::ResourceTable::default());
        let id = Uuid::new_v4();
        let first = key(&main, &child, id, 0, "a");
        assert_eq!(first, key(&loaded, &child, id, 0, "a"));
        assert_ne!(first, key(&main, &other, id, 0, "a"));
        assert_ne!(first, key(&other, &child, id, 0, "a"));
        assert_ne!(first, key(&main, &child, id, 1, "a"));
        assert_ne!(first, key(&main, &child, id, 0, "b"));
        assert_ne!(first, key(&main, &child, Uuid::new_v4(), 0, "a"));
    }
}
