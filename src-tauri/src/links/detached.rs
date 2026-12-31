//! A detached dynamic module uses a tab ID, not its slug, in the route.
//! Only the trusted opener may bind the verified tab declaration. Neither
//! the child renderer nor its persisted UI handoff supplies that authority.
use super::reviews::DENIED;
use crate::{state::AppState, windowing::origin::main_shell_allowed};
use serde::Deserialize;
use std::sync::Arc;
use tauri::{AppHandle, Manager, ResourceTable, WebviewWindow};

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct LinkTab {
    pub(super) slug: String,
    pub(super) kind: String,
}

impl tauri::Resource for LinkTab {}

fn valid_route(kind: &str, id: &str) -> bool {
    kind == "plugin"
        && id.strip_prefix("plugin-").is_some_and(|part| {
            (1..=100).contains(&part.len())
                && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

pub(super) fn binding(table: &ResourceTable) -> Option<Arc<LinkTab>> {
    table
        .names()
        .find_map(|(id, _)| table.get::<LinkTab>(id).ok())
}

impl LinkTab {
    pub(crate) fn check_opener(
        &self,
        app: &AppHandle,
        sender: &WebviewWindow,
        kind: &str,
        id: &str,
    ) -> Result<(), String> {
        if !valid_route(kind, id) || !main_shell_allowed(app, sender) {
            return Err(DENIED.into());
        }
        app.state::<AppState>()
            .plugins
            .link_activation(&self.slug, Some(&self.kind))
            .map_err(|_| DENIED.to_string())?;
        Ok(())
    }

    pub(crate) fn check_existing(&self, existing: &WebviewWindow) -> Result<(), String> {
        if binding(&existing.resources_table()).as_deref() != Some(self) {
            return Err(DENIED.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::links::reviews::WindowLease;
    use serde_json::json;

    #[test]
    fn only_a_dynamic_module_tab_has_a_bindable_route() {
        assert!(valid_route("plugin", "plugin-8afe-a1"));
        for (kind, id) in [
            ("plugin", "mail"),
            ("plugin", "plugin-"),
            ("plugin", "plugin-x#main"),
            ("plugin", "plugin-x%2Fy"),
            ("notes", "plugin-other"),
            ("terminal", "plugin-other"),
        ] {
            assert!(!valid_route(kind, id));
        }
        assert!(!valid_route(
            "plugin",
            &format!("plugin-{}", "a".repeat(101))
        ));
        assert!(
            serde_json::from_value::<LinkTab>(json!({
                "slug":"mail","kind":"reader","label":"main"
            }))
            .is_err()
        );
    }

    #[test]
    fn assigning_or_removing_a_tab_declaration_invalidates_unsigned_pending_work() {
        let mut table = ResourceTable::default();
        let old = WindowLease::acquire(&mut table);
        let id = table.add(LinkTab {
            slug: "hello-plugin".into(),
            kind: "hello-plugin".into(),
        });
        assert!(!old.live(&table));
        let lease = WindowLease::acquire(&mut table);
        assert!(lease.live(&table));
        assert_eq!(lease.tab.as_ref().unwrap().kind, "hello-plugin");
        assert!(!lease.live(&ResourceTable::default()));
        table.close(id).unwrap();
        assert!(!lease.live(&table));
        table.add(LinkTab {
            slug: "hello-plugin".into(),
            kind: "hello-plugin".into(),
        });
        assert!(!lease.live(&table));
    }
}
