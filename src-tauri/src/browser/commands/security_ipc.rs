use super::*;

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DisplayChange {
    identity: String,
    generation: String,
    expected: bool,
    show_completed: bool,
}

impl DisplayChange {
    fn check(&self, id: &str, generation: &str, current: bool) -> Result<bool, BrowserError> {
        if self.identity != id || self.generation != generation || self.expected != current {
            return Err(stale("settings-identity"));
        }
        Ok(self.show_completed)
    }
}

/// Settings has no browser lease when no workspace is mounted. Bind display
/// changes to the observed native regular identity, profile generation and
/// previous value; do not silently target a replacement foreground identity.
#[tauri::command]
pub async fn browser_settings_scope(
    app: AppHandle,
    window: WebviewWindow,
    change: Option<DisplayChange>,
) -> Result<serde_json::Value, BrowserError> {
    if !main_shell_allowed(&app, &window) {
        return Err(policy("settings-owner"));
    }
    run(app, move |_, st| {
        let rt = &st.core.browser;
        rt.sync_generation();
        with_db(st, |db| {
            let _guard = rt.proxy_transition();
            let service = rt.service_for("main")?;
            let id = service
                .scoped_id()
                .ok_or_else(|| stale("settings-identity"))?;
            if service.paths.private_browser() || service.paths.remote_browser() {
                return Err(policy("settings-owner"));
            }
            let generation = rt.current_generation();
            let report = service.security_report();
            let show = service.settings(db, |db| {
                use crate::browser::identity::copy::{display_completed, set_display_completed};
                let previous = display_completed(db)?;
                let Some(edit) = change else {
                    return Ok(previous);
                };
                let next = edit.check(id, &generation, previous)?;
                set_display_completed(db, next)?;
                Ok(next)
            })?;
            Ok(serde_json::json!({
                "identity": id, "generation": generation, "showCompleted": show, "security": report
            }))
        })
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_edits_cannot_overwrite_the_destination_or_a_new_value() {
        let c = DisplayChange {
            identity: "a".into(),
            generation: "one".into(),
            expected: true,
            show_completed: false,
        };
        assert!(!c.check("a", "one", true).unwrap());
        for (id, g, current) in [("b", "one", true), ("a", "two", true), ("a", "one", false)] {
            assert_eq!(
                c.check(id, g, current).unwrap_err().detail_id.as_deref(),
                Some("settings-identity")
            );
        }
    }
}
