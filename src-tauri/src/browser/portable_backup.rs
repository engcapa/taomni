//! Stage only a typed, portable view of ordinary identities. The backup
//! walker has no access to the browser's normal/remote/private data trees.
use super::{history::HistoryStore, identity, model::*, preferences, store};
use crate::runtime::paths::ProfilePaths;
use rusqlite::{Connection, OpenFlags};
use std::{collections::BTreeSet, io::Write, path::Path};
use taomni_browser_routing::portable as p;
fn failure(s: &str) -> BrowserError {
    BrowserError::storage(s)
}
fn network(n: &BrowserNetworkPreferences) -> p::Network {
    match n.mode.as_str() {
        "none" => p::Network::Direct,
        "app" => p::Network::Application,
        "custom"
            if n.custom.mode == "manual"
                && n.custom.username.is_empty()
                && n.custom.password_ref.is_empty()
                && !n.custom.host.is_empty()
                && n.custom.port > 0 =>
        {
            p::Network::Manual {
                kind: if n.custom.kind == "socks5" {
                    p::ProxyKind::Socks5
                } else {
                    p::ProxyKind::Http
                },
                host: n.custom.host.clone(),
                port: n.custom.port,
            }
        }
        _ => p::Network::Reconfigure,
    }
}
fn portable_prefs(v: BrowserPreferences, show: bool) -> p::Preferences {
    p::Preferences {
        link: if v.link_target == "system" {
            p::LinkTarget::System
        } else {
            p::LinkTarget::Internal
        },
        search: v.search_template,
        network: network(&v.network),
        html_scripts: v.local_html.scripts,
        html_network: if v.local_html.network_policy == "ask" {
            p::HtmlNetwork::Ask
        } else {
            p::HtmlNetwork::Block
        },
        html_route: network(&v.local_html.network),
        show_completed: show,
    }
}
fn safe_file(path: &Path) -> Result<bool, BrowserError> {
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Ok(m) if m.is_file() && !crate::plugin::data_contract::is_link(&m) => Ok(true),
        _ => Err(failure("browser-backup-storage")),
    }
}
fn read_identity(
    paths: &ProfilePaths,
    entry: &identity::IdentitySummary,
    history: bool,
    now: u64,
    limit: &mut usize,
) -> Result<p::Identity, BrowserError> {
    let id = identity::storage::safe_identity_id(&entry.id)?;
    let mut scoped = paths.clone();
    let root = identity::storage::identities_root(paths).join(id);
    if !super::paths::ensure_beneath(&paths.data, &root, false)? {
        return Err(failure("browser-backup-storage"));
    }
    scoped.browser_partition = Some(root.clone());
    let config = root.join("settings.sqlite");
    let (prefs, bookmarks, show) = if safe_file(&config)? {
        let c = Connection::open_with_flags(
            config,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|_| failure("browser-backup-settings"))?;
        c.execute_batch("PRAGMA trusted_schema=OFF;BEGIN;")
            .map_err(|_| failure("browser-backup-settings"))?;
        let count: i64 = c
            .query_row("SELECT COUNT(*) FROM browser_bookmarks", [], |r| r.get(0))
            .map_err(|_| failure("browser-backup-settings"))?;
        if usize::try_from(count).map_or(true, |n| n > *limit) {
            return Err(failure("browser-backup-size"));
        }
        let display_exists:bool=c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name='browser_download_display')",[],|r|r.get(0)).map_err(|_|failure("browser-backup-settings"))?;
        let show = if display_exists {
            identity::copy::display_completed(&c)?
        } else {
            true
        };
        (
            preferences::read_preferences(&c)?,
            store::list_bookmarks(&c)?,
            show,
        )
    } else {
        (BrowserPreferences::default(), vec![], true)
    };
    *limit = limit
        .checked_sub(bookmarks.len())
        .ok_or_else(|| failure("browser-backup-size"))?;
    let mut visits = Vec::new();
    if history
        && super::paths::ensure_beneath(&paths.data, &super::paths::private_dir(&scoped), false)?
        && safe_file(&super::paths::browsing_db_path(&scoped))?
    {
        for x in HistoryStore::backup_visits(&scoped, *limit, now)? {
            visits.push(p::Visit {
                url: x.url,
                title: x.title,
                visited_at: x.visited_at,
            })
        }
        *limit = limit
            .checked_sub(visits.len())
            .ok_or_else(|| failure("browser-backup-size"))?;
    }
    Ok(p::Identity {
        id: entry.id.clone(),
        name: entry.name.clone(),
        enabled: entry.state == identity::IdentityState::Active,
        icon: entry.avatar_ref.clone().filter(|s| p::safe_icon(s)),
        color: entry.color.clone().filter(|s| p::safe_color(s)),
        preferences: portable_prefs(prefs, show),
        bookmarks: bookmarks
            .into_iter()
            .map(|x| p::Bookmark {
                url: x.url,
                title: x.title,
            })
            .collect(),
        history: history.then_some(visits),
    })
}
pub(crate) fn export(
    paths: &ProfilePaths,
    history: bool,
) -> Result<Option<p::Profile>, BrowserError> {
    let Some(catalog) =
        identity::storage::read_directory_file::<identity::directory::StoredDirectory>(paths)?
    else {
        return Ok(None);
    };
    identity::directory::validate_directory(&catalog)?;
    let unavailable = catalog
        .rules
        .iter()
        .filter(|r| !catalog.identities.iter().any(|i| i.id == r.identity_id))
        .map(|r| r.identity_id.clone())
        .collect::<BTreeSet<_>>();
    let mut remaining = p::MAX_ENTRIES;
    let now = store::now_ms();
    let mut identities = Vec::new();
    for e in &catalog.identities {
        identities.push(read_identity(paths, e, history, now, &mut remaining)?)
    }
    let data = p::Profile {
        version: 1,
        default_id: catalog.default_id,
        last_id: catalog
            .last_regular_id
            .filter(|id| identities.iter().any(|i| i.enabled && i.id == *id)),
        startup: catalog.startup,
        identities,
        rules: catalog.rules,
        unavailable_targets: unavailable.into_iter().collect(),
        history_included: history,
    };
    data.validate().map_err(failure)?;
    Ok(Some(data))
}
pub(crate) fn write_stage(data: &p::Profile, path: &Path) -> Result<(), String> {
    let bytes = p::encode(data).map_err(str::to_owned)?;
    let mut opts = std::fs::OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(path).map_err(|_| "browser-backup-staging")?;
    f.write_all(&bytes)
        .and_then(|()| f.sync_all())
        .map_err(|_| "browser-backup-staging".into())
}
pub(crate) fn parse(bytes: &[u8]) -> Result<p::Profile, String> {
    p::decode(bytes).map_err(str::to_owned)
}

/// Called only on the acquired hot-backup copy, never on the live app DB.
/// Legacy browser singleton rows must not travel around the typed export.
pub(crate) fn omit_legacy_snapshot_rows(snapshot: &Connection) -> Result<(), String> {
    let mut changed = false;
    snapshot
        .execute_batch("PRAGMA secure_delete=ON;")
        .map_err(|_| "browser-backup-snapshot")?;
    let tx = snapshot
        .unchecked_transaction()
        .map_err(|_| "browser-backup-snapshot")?;
    for table in [
        "browser_preferences",
        "browser_bookmarks",
        "browser_download_display",
    ] {
        let exists: bool = tx
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
                [table],
                |r| r.get(0),
            )
            .map_err(|_| "browser-backup-snapshot")?;
        if exists {
            changed |= tx
                .execute(&format!("DELETE FROM {table}"), [])
                .map_err(|_| "browser-backup-snapshot")?
                > 0;
        }
    }
    tx.commit().map_err(|_| "browser-backup-snapshot")?;
    if changed {
        snapshot
            .execute_batch("VACUUM;")
            .map_err(|_| "browser-backup-snapshot")?;
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::{service::BrowserRuntime, tests::harness::Harness};
    #[test]
    fn export_only_reads_selected_ordinary_fields_and_recent_opt_in_visits() {
        let h = Harness::new();
        let rt = BrowserRuntime::new(h.paths.clone(), h.generation.clone());
        rt.open_window(None, &h.db, &h.vault, "main", "backup", None, None, None)
            .unwrap();
        let svc = rt.service_for("main").unwrap();
        let id = svc.scoped_id().unwrap();
        svc.settings(&h.db, |c| {
            let mut pref = preferences::read_preferences(c)?;
            pref.network.mode = "custom".into();
            pref.network.custom.username = "fixture-no-export".into();
            pref.network.custom.password_ref = "vault:fake-fixture-reference".into();
            preferences::write_preferences(c, pref.revision, &pref)?;
            store::add_bookmark(c, "Shared", "https://book.example/")?;
            Ok(())
        })
        .unwrap();
        let scoped = identity::storage::scoped_paths(&h.paths, id).unwrap();
        let mut hist = HistoryStore::open(&scoped).unwrap();
        let g = hist.history_generation().unwrap();
        let now = store::now_ms();
        hist.add_visit("https://visit.example/", "Ordinary visit", now, g)
            .unwrap()
            .unwrap();
        let trap = super::super::paths::private_dir(&scoped).join("outside-schema-marker.txt");
        std::fs::write(&trap, "never-archive-this-marker").unwrap();
        let normal = export(&h.paths, false).unwrap().unwrap();
        let encoded = p::encode(&normal).unwrap();
        let text = std::str::from_utf8(&encoded).unwrap();
        assert!(text.contains("book.example"));
        assert!(!text.contains("visit.example"));
        for s in [
            "fixture-no-export",
            "fake-fixture-reference",
            "never-archive-this-marker",
        ] {
            assert!(!text.contains(s));
        }
        assert!(matches!(
            normal.identities[0].preferences.network,
            p::Network::Reconfigure
        ));
        let opt = export(&h.paths, true).unwrap().unwrap();
        assert_eq!(
            opt.identities[0].history.as_ref().unwrap()[0].url,
            "https://visit.example/"
        );
        assert_eq!(
            std::fs::read_to_string(trap).unwrap(),
            "never-archive-this-marker"
        );
    }
}
