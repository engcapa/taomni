//! Browser preference validation and optimistic-concurrency persistence
//! (design §3.4/§6.2, contract §1).
//!
//! Preferences are the single source of truth for link handling, search
//! template, browser egress and local-HTML policy. Every write validates the
//! submitted object again in Core, applies `expectedRevision` with a
//! compare-and-set update, and returns the last confirmed value on conflict or
//! failure so the renderer never reports a save that did not persist.

use super::model::{
    BrowserError, BrowserLinkTarget, BrowserNetworkPreferences, BrowserPreferences, BrowserRect,
    ErrorCode, LocalHtmlPreferences, PREFERENCES_SCHEMA,
};
use super::network::{EgressMode, validate_custom_config};
use super::policy::validate_search_template;
use super::store::{self, BookmarkMutation, StoredPreferencesRow};
use rusqlite::Connection;

pub const LINK_TARGETS: [&str; 2] = ["internal", "system"];
pub const NETWORK_POLICIES: [&str; 2] = ["block", "ask"];
const MAX_PROXY_HOST: usize = 255;
const MAX_PROXY_FIELD: usize = 512;

#[derive(Debug, Clone, PartialEq)]
pub enum PreferencesWriteOutcome {
    Accepted(BrowserPreferences),
    Conflict(BrowserPreferences),
}

fn validate_link_target(value: &str) -> Result<(), BrowserError> {
    if LINK_TARGETS.contains(&value) {
        Ok(())
    } else {
        Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("link-target"))
    }
}

fn validate_network(network: &BrowserNetworkPreferences) -> Result<(), BrowserError> {
    EgressMode::parse(&network.mode)?;
    validate_custom_config(&network.custom)?;
    let host = &network.custom.host;
    if host.chars().any(char::is_control) || host.len() > MAX_PROXY_HOST {
        return Err(BrowserError::new(ErrorCode::ProxyFailed, false).detail("proxy-host"));
    }
    for (value, detail) in [
        (&network.custom.username, "proxy-username"),
        (&network.custom.password_ref, "proxy-password-ref"),
        (&network.custom.session_id, "proxy-session"),
    ] {
        if value.chars().any(char::is_control) || value.len() > MAX_PROXY_FIELD {
            return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail(detail));
        }
    }
    Ok(())
}

fn validate_local_html(local: &LocalHtmlPreferences) -> Result<(), BrowserError> {
    if !NETWORK_POLICIES.contains(&local.network_policy.as_str()) {
        return Err(
            BrowserError::new(ErrorCode::PolicyDenied, false).detail("local-network-policy")
        );
    }
    validate_network(&local.network)
}

/// Re-validate every preference field before persisting (design §3.4/§5.2).
///
/// Incomplete custom-proxy fields (empty host, session not yet chosen) are
/// allowed to be saved so the editor can be finished later; connecting with an
/// incomplete route fails closed with `PROXY_FAILED` at resolution time.
pub fn validate_preferences(preferences: &BrowserPreferences) -> Result<(), BrowserError> {
    validate_link_target(&preferences.link_target)?;
    validate_search_template(&preferences.search_template)?;
    validate_network(&preferences.network)?;
    validate_local_html(&preferences.local_html)?;
    Ok(())
}

fn parse_network(raw: &str) -> BrowserNetworkPreferences {
    serde_json::from_str::<BrowserNetworkPreferences>(raw)
        .ok()
        .filter(|network| validate_network(network).is_ok())
        .unwrap_or_default()
}

fn parse_local_html(raw: &str) -> LocalHtmlPreferences {
    serde_json::from_str::<LocalHtmlPreferences>(raw)
        .ok()
        .filter(|local| validate_local_html(local).is_ok())
        .unwrap_or_default()
}

/// Materialize preferences from a stored row. Corrupt individual columns fall
/// back to safe defaults while keeping the stored revision; a newer schema is
/// never reinterpreted or overwritten.
pub fn preferences_from_row(row: StoredPreferencesRow) -> Result<BrowserPreferences, BrowserError> {
    if row.schema_version > PREFERENCES_SCHEMA {
        return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("preferences-schema"));
    }
    let link_target = if LINK_TARGETS.contains(&row.link_target.as_str()) {
        row.link_target
    } else {
        "internal".into()
    };
    let search_template = match validate_search_template(&row.search_template) {
        Ok(parsed) => parsed.to_string(),
        Err(_) => super::model::DEFAULT_SEARCH_TEMPLATE.into(),
    };
    Ok(BrowserPreferences {
        schema_version: PREFERENCES_SCHEMA,
        revision: row.revision,
        link_target,
        search_template,
        network: parse_network(&row.network),
        local_html: parse_local_html(&row.local_html),
    })
}

pub fn read_preferences(conn: &Connection) -> Result<BrowserPreferences, BrowserError> {
    match store::load_preferences_row(conn)? {
        Some(row) => preferences_from_row(row),
        None => Ok(BrowserPreferences::default()),
    }
}

/// Write preferences with optimistic concurrency. Validation failures and
/// storage errors leave the previously committed row untouched.
pub fn write_preferences(
    conn: &Connection,
    expected_revision: u64,
    preferences: &BrowserPreferences,
) -> Result<PreferencesWriteOutcome, BrowserError> {
    validate_preferences(preferences)?;
    let mut normalized = preferences.clone();
    normalized.schema_version = PREFERENCES_SCHEMA;
    normalized.revision = expected_revision.saturating_add(1);
    if normalized.search_template != preferences.search_template.trim() {
        normalized.search_template = preferences.search_template.trim().to_string();
    }
    if store::update_preferences_row(conn, expected_revision, &normalized)? {
        return Ok(PreferencesWriteOutcome::Accepted(normalized));
    }
    let current = read_preferences(conn)?;
    Ok(PreferencesWriteOutcome::Conflict(current))
}

/// Narrow read for link dispatchers: only the committed link target and its
/// revision leave Core, never history or proxy credentials (contract §1).
pub fn read_link_target(conn: &Connection) -> Result<BrowserLinkTarget, BrowserError> {
    let row = conn
        .query_row(
            "SELECT schema_version, revision, link_target FROM browser_preferences WHERE id = 1",
            [],
            |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, String>(2)?,
                ))
            },
        )
        .ok();
    let Some((schema_version, revision, link_target)) = row else {
        return Ok(BrowserLinkTarget {
            link_target: "internal".into(),
            revision: 0,
        });
    };
    if schema_version.max(0) as u32 > PREFERENCES_SCHEMA {
        return Err(BrowserError::new(ErrorCode::Unsupported, false).detail("preferences-schema"));
    }
    Ok(BrowserLinkTarget {
        link_target: if LINK_TARGETS.contains(&link_target.as_str()) {
            link_target
        } else {
            "internal".into()
        },
        revision: revision.max(0) as u64,
    })
}

/// True when the effective browser or local-HTML egress declaration changed so
/// the route must be resolved again before new requests are allowed.
pub fn egress_changed(old: &BrowserPreferences, new: &BrowserPreferences) -> bool {
    old.network != new.network || old.local_html.network != new.local_html.network
}

/// Compact view of a browser bookmark operation result for `library.apply`.
pub fn library_operation_result(mutation: &BookmarkMutation) -> serde_json::Value {
    mutation.to_result()
}

/// Result payload for `library.read`.
pub fn library_read_result(bookmarks: Vec<super::model::BrowserBookmark>) -> serde_json::Value {
    serde_json::json!({ "bookmarks": bookmarks })
}

/// History clear scope flags shared by `history.clear` and `browser_data_clear`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearOptions {
    pub clear_history: bool,
    pub clear_restore: bool,
    pub clear_site_data: bool,
    pub clear_download_records: bool,
}

impl ClearOptions {
    pub fn any(self) -> bool {
        self.clear_history
            || self.clear_restore
            || self.clear_site_data
            || self.clear_download_records
    }
}

/// Validate a layout rectangle sent by the trusted shell. Coordinates are CSS
/// pixels in the owning window's client area and must be finite/non-negative.
pub fn validate_layout(rect: &BrowserRect) -> Result<(), BrowserError> {
    if !rect.is_valid() {
        return Err(BrowserError::new(ErrorCode::PolicyDenied, false).detail("layout-rect"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::model::{
        DEFAULT_SEARCH_TEMPLATE, DUCKDUCKGO_SEARCH_TEMPLATE, GOOGLE_SEARCH_TEMPLATE,
    };
    use crate::browser::store as browser_store;

    fn db() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        browser_store::init_tables(&conn).unwrap();
        conn
    }

    fn custom(host: &str, port: u16, password_ref: &str) -> BrowserNetworkPreferences {
        let mut network = BrowserNetworkPreferences::default();
        network.mode = "custom".into();
        network.custom.host = host.into();
        network.custom.port = port;
        network.custom.password_ref = password_ref.into();
        network
    }

    #[test]
    fn defaults_match_the_contract() {
        let conn = db();
        let prefs = read_preferences(&conn).unwrap();
        assert_eq!(prefs.schema_version, PREFERENCES_SCHEMA);
        assert_eq!(prefs.revision, 0);
        assert_eq!(prefs.link_target, "internal");
        assert_eq!(prefs.search_template, DEFAULT_SEARCH_TEMPLATE);
        assert_eq!(prefs.network.mode, "none");
        assert!(prefs.local_html.scripts);
        assert_eq!(prefs.local_html.network_policy, "block");
        assert_eq!(prefs.local_html.network.mode, "app");
        let link = read_link_target(&conn).unwrap();
        assert_eq!(link.link_target, "internal");
        assert_eq!(link.revision, 0);
    }

    #[test]
    fn write_validates_template_network_and_local_html() {
        let conn = db();
        let mut prefs = BrowserPreferences::default();
        prefs.search_template = "http://insecure.example/search?q={query}".into();
        assert_eq!(
            write_preferences(&conn, 0, &prefs).unwrap_err().code,
            ErrorCode::InvalidUrl
        );
        prefs.search_template = GOOGLE_SEARCH_TEMPLATE.into();
        prefs.link_target = "external".into();
        assert!(write_preferences(&conn, 0, &prefs).is_err());
        prefs.link_target = "system".into();
        prefs.network = custom("", 3128, "plaintext-secret");
        assert_eq!(
            write_preferences(&conn, 0, &prefs).unwrap_err().code,
            ErrorCode::PolicyDenied
        );
        prefs.network = custom("proxy.local", 0, "");
        assert!(write_preferences(&conn, 0, &prefs).is_err());
        prefs.network = custom("", 3128, "");
        prefs.local_html.network_policy = "always".into();
        assert!(write_preferences(&conn, 0, &prefs).is_err());
        // Incomplete custom host saves, but resolution fails closed later.
        prefs.local_html.network_policy = "ask".into();
        let outcome = write_preferences(&conn, 0, &prefs).unwrap();
        let PreferencesWriteOutcome::Accepted(saved) = outcome else {
            panic!("expected accepted");
        };
        assert_eq!(saved.revision, 1);
        assert_eq!(saved.link_target, "system");
        assert_eq!(saved.local_html.scripts, true);
        assert_eq!(read_preferences(&conn).unwrap().network.mode, "custom");
    }

    #[test]
    fn revision_conflict_returns_the_last_confirmed_value() {
        let conn = db();
        let mut prefs = BrowserPreferences::default();
        prefs.search_template = DUCKDUCKGO_SEARCH_TEMPLATE.into();
        let PreferencesWriteOutcome::Accepted(first) = write_preferences(&conn, 0, &prefs).unwrap()
        else {
            panic!("expected accepted");
        };
        assert_eq!(first.revision, 1);
        let mut second = prefs.clone();
        second.link_target = "system".into();
        let PreferencesWriteOutcome::Conflict(conflict) =
            write_preferences(&conn, 0, &second).unwrap()
        else {
            panic!("expected conflict");
        };
        assert_eq!(conflict.revision, 1);
        assert_eq!(conflict.link_target, "internal");
        assert_eq!(conflict.search_template, DUCKDUCKGO_SEARCH_TEMPLATE);
        // Re-applying against the returned revision succeeds.
        let PreferencesWriteOutcome::Accepted(third) =
            write_preferences(&conn, conflict.revision, &second).unwrap()
        else {
            panic!("expected accepted retry");
        };
        assert_eq!(third.revision, 2);
        assert_eq!(read_link_target(&conn).unwrap().link_target, "system");
    }

    #[test]
    fn corrupt_stored_fields_fall_back_safely_and_newer_schema_is_preserved() {
        let conn = db();
        conn.execute(
            "UPDATE browser_preferences SET revision = 4, link_target = 'weird',
                    search_template = 'not-a-url', network = '{broken', local_html = '[]'
             WHERE id = 1",
            [],
        )
        .unwrap();
        let prefs = read_preferences(&conn).unwrap();
        assert_eq!(prefs.revision, 4);
        assert_eq!(prefs.link_target, "internal");
        assert_eq!(prefs.search_template, DEFAULT_SEARCH_TEMPLATE);
        assert_eq!(prefs.network.mode, "app");
        assert!(prefs.local_html.scripts);
        conn.execute(
            "UPDATE browser_preferences SET schema_version = 7 WHERE id = 1",
            [],
        )
        .unwrap();
        assert_eq!(
            read_preferences(&conn).unwrap_err().code,
            ErrorCode::Unsupported
        );
        assert_eq!(
            read_link_target(&conn).unwrap_err().code,
            ErrorCode::Unsupported
        );
        let mut prefs = BrowserPreferences::default();
        prefs.link_target = "system".into();
        assert_eq!(
            write_preferences(&conn, 4, &prefs).unwrap_err().code,
            ErrorCode::Unsupported
        );
    }

    #[test]
    fn egress_changes_are_detected_for_route_refresh() {
        let base = BrowserPreferences::default();
        let mut changed = base.clone();
        changed.link_target = "system".into();
        assert!(!egress_changed(&base, &changed));
        changed = base.clone();
        changed.local_html.network.mode = "none".into();
        assert!(egress_changed(&base, &changed));
        changed = base.clone();
        changed.network.mode = "custom".into();
        assert!(egress_changed(&base, &changed));
    }

    #[test]
    fn layout_validation_rejects_negative_or_non_finite_rects() {
        assert!(
            validate_layout(&BrowserRect {
                x: 0.0,
                y: 0.0,
                width: 100.0,
                height: 50.0
            })
            .is_ok()
        );
        assert!(
            validate_layout(&BrowserRect {
                x: -1.0,
                y: 0.0,
                width: 100.0,
                height: 50.0
            })
            .is_err()
        );
        assert!(
            validate_layout(&BrowserRect {
                x: 0.0,
                y: 0.0,
                width: f64::NAN,
                height: 1.0
            })
            .is_err()
        );
    }
}
