//! Consume the one validated portable archive member after the application
//! restore coordinator invalidates all old profile generations. Data becomes
//! visible in one catalog replacement, never under an archived physical ID.
use super::{
    history::{HISTORY_RETENTION_MS, HistoryStore},
    identity,
    model::*,
    preferences,
    service::BrowserService,
    store,
};
use crate::runtime::paths::ProfilePaths;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
    sync::{LazyLock, Mutex},
};
use taomni_browser_routing::{portable as p, portable_mapping as mapping};
mod files;
const PAYLOAD: &str = ".browser-restore-v1.json";
const PLAN: &str = ".browser-restore-plan-v1.json";
fn bad(s: &str) -> BrowserError {
    BrowserError::storage(s)
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Plan {
    operation: String,
    digest: String,
    map: BTreeMap<String, String>,
}
impl Plan {
    fn target(&self, id: &str) -> Result<&str, BrowserError> {
        self.map
            .get(id)
            .map(String::as_str)
            .ok_or_else(|| bad("browser-restore-mapping"))
    }
    fn marker(&self, id: &str) -> String {
        format!("{}:{}", self.operation, id)
    }
}
static IMPORT: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
fn restore_network(network: &p::Network) -> BrowserNetworkPreferences {
    let mut n = BrowserNetworkPreferences::web_default();
    match network {
        p::Network::Direct => {}
        p::Network::Application => n.mode = "app".into(),
        p::Network::Reconfigure => {
            n.mode = "custom".into();
            n.custom.mode = "session".into();
            n.custom.session_id.clear();
        }
        p::Network::Manual { kind, host, port } => {
            n.mode = "custom".into();
            n.custom.mode = "manual".into();
            n.custom.kind = if *kind == p::ProxyKind::Socks5 {
                "socks5"
            } else {
                "http"
            }
            .into();
            n.custom.host = host.clone();
            n.custom.port = *port;
        }
    }
    n
}
fn materialize(
    paths: &ProfilePaths,
    pref: &p::Identity,
    id: &str,
    plan: &Plan,
) -> Result<(), BrowserError> {
    let root = identity::storage::identities_root(paths);
    let target = root.join(id);
    let stage = root.join(format!(".restore-stage-{id}"));
    let marker = plan.marker(id);
    if super::paths::ensure_beneath(&paths.data, &target, false)? {
        // Final dirs are never rebuilt or written unless their local operation
        // marker proves a previous run completed the atomic stage rename.
        return if files::read(&target.join(files::OWNER), 96)?.as_deref() == Some(marker.as_bytes())
        {
            Ok(())
        } else {
            Err(bad("browser-restore-collision"))
        };
    }
    files::prepare_stage(paths, &stage, marker.as_bytes())?;
    let mut isolated = paths.clone();
    isolated.browser_partition = Some(stage.clone());
    super::paths::ensure_beneath(&paths.data, &stage.join("sites"), true)?;
    super::paths::ensure_beneath(&paths.data, &stage.join("private"), true)?;
    let service = BrowserService::new(isolated.clone(), plan.operation.clone());
    let empty =
        rusqlite::Connection::open_in_memory().map_err(|_| bad("browser-restore-settings"))?;
    service.settings(&empty, |conn| {
        let mut cfg = BrowserPreferences::default();
        let b = &pref.preferences;
        cfg.link_target = if b.link == p::LinkTarget::System {
            "system"
        } else {
            "internal"
        }
        .into();
        cfg.search_template = b.search.clone();
        cfg.network = restore_network(&b.network);
        cfg.local_html.network = restore_network(&b.html_route);
        cfg.local_html.scripts = b.html_scripts;
        cfg.local_html.network_policy = if b.html_network == p::HtmlNetwork::Ask {
            "ask"
        } else {
            "block"
        }
        .into();
        if !matches!(
            preferences::write_preferences(conn, 0, &cfg)?,
            preferences::PreferencesWriteOutcome::Accepted(_)
        ) {
            return Err(bad("browser-restore-settings"));
        }
        let tx = conn
            .unchecked_transaction()
            .map_err(|_| bad("browser-restore-settings"))?;
        for item in &pref.bookmarks {
            store::add_bookmark(&tx, &item.title, &item.url)?;
        }
        identity::copy::set_display_completed(&tx, b.show_completed)?;
        tx.commit().map_err(|_| bad("browser-restore-settings"))
    })?;
    if let Some(visits) = pref.history.as_ref().filter(|v| !v.is_empty()) {
        let mut db = HistoryStore::open(&isolated)?;
        let generation = db.history_generation()?;
        let now = store::now_ms();
        let mut ordered: Vec<_> = visits
            .iter()
            .filter(|v| {
                v.visited_at <= now && v.visited_at >= now.saturating_sub(HISTORY_RETENTION_MS)
            })
            .collect();
        ordered.sort_by_key(|v| v.visited_at);
        for v in ordered {
            db.add_visit(&v.url, &v.title, v.visited_at, generation)?
                .ok_or_else(|| bad("browser-restore-history"))?;
        }
    }
    files::sync_dir(&stage.join("private"))?;
    files::sync_dir(&stage)?;
    // Within the serialized restore barrier this generated, previously
    // nonexistent target is not known to the UI, native engines or archive.
    if fs::symlink_metadata(&target).is_ok() {
        return Err(bad("browser-restore-collision"));
    }
    files::publish_dir(&stage, &target)?;
    files::sync_dir(&root)
}
pub(super) fn apply_pending(paths: &ProfilePaths) -> Result<(), BrowserError> {
    let _guard = IMPORT.lock().unwrap_or_else(|e| e.into_inner());
    let file = paths.data.join(PAYLOAD);
    let journal = paths.data.join(PLAN);
    // Read the fixed file only; never scan for profiles, sites or keys.
    let Some(bytes) = files::read(&file, p::MAX_BYTES)? else {
        // A crash between consuming the payload and removing the plan needs
        // no duplicate import. Clean only a plan known to the committed catalog.
        if let Some(raw) = files::read(&journal, 512 * 1024)? {
            let plan: Plan =
                serde_json::from_slice(&raw).map_err(|_| bad("browser-restore-plan"))?;
            if identity::storage::read_directory_file::<identity::directory::StoredDirectory>(
                paths,
            )?
            .is_some_and(|c| c.last_import.as_deref() == Some(plan.operation.as_str()))
            {
                files::remove_file(&journal)?;
            }
        }
        return Ok(());
    };
    let archive = p::decode(&bytes).map_err(bad)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    drop(bytes);
    let plan = if let Some(raw) = files::read(&journal, 512 * 1024)? {
        serde_json::from_slice::<Plan>(&raw).map_err(|_| bad("browser-restore-plan"))?
    } else {
        let p = Plan {
            operation: uuid::Uuid::new_v4().simple().to_string(),
            digest: digest.clone(),
            map: mapping::sources(&archive)
                .into_iter()
                .map(|id| (id.into(), identity::new_id("idn")))
                .collect(),
        };
        files::new_file(
            &journal,
            &serde_json::to_vec(&p).map_err(|_| bad("browser-restore-plan"))?,
        )?;
        p
    };
    if plan.digest != digest
        || plan.operation.len() != 32
        || !plan.operation.bytes().all(|v| v.is_ascii_hexdigit())
    {
        return Err(bad("browser-restore-plan"));
    }
    mapping::validate(&archive, &plan.map).map_err(bad)?;
    let prior =
        identity::storage::read_directory_file::<identity::directory::StoredDirectory>(paths)?;
    if let Some(c) = &prior {
        identity::directory::validate_directory(c)?;
    }
    if !prior
        .as_ref()
        .is_some_and(|c| c.last_import.as_deref() == Some(plan.operation.as_str()))
    {
        let default_id = plan.target(&archive.default_id)?.to_string();
        let mut identities = Vec::new();
        for record in &archive.identities {
            let id = plan.target(&record.id)?;
            if prior.as_ref().is_some_and(|prior| {
                prior.identities.iter().any(|v| v.id == id)
                    || prior.cleanup_pending.iter().any(|v| v == id)
            }) {
                return Err(bad("browser-restore-collision"));
            }
            materialize(paths, record, id, &plan)?;
            identities.push(identity::IdentitySummary {
                id: id.into(),
                name: record.name.clone(),
                avatar_ref: record.icon.clone(),
                color: record.color.clone(),
                state: if record.enabled {
                    identity::IdentityState::Active
                } else {
                    identity::IdentityState::Disabled
                },
                is_default: id == default_id,
                revision: 1,
            });
        }
        let rules = archive
            .rules
            .iter()
            .map(|r| {
                Ok(identity::routes::RouteRule {
                    id: identity::new_id("rule"),
                    selector: r.selector.clone(),
                    identity_id: plan.target(&r.identity_id)?.into(),
                })
            })
            .collect::<Result<_, BrowserError>>()?;
        let cleanup_pending = prior
            .iter()
            .flat_map(|c| {
                c.cleanup_pending
                    .iter()
                    .cloned()
                    .chain(c.identities.iter().map(|v| v.id.clone()))
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let new = identity::directory::StoredDirectory {
            last_import: Some(plan.operation.clone()),
            startup: archive.startup,
            format_version: identity::IDENTITY_SCHEMA,
            revision: prior.as_ref().map_or(1, |v| v.revision.saturating_add(1)),
            default_id,
            last_regular_id: archive
                .last_id
                .as_deref()
                .map(|id| plan.target(id).map(str::to_owned))
                .transpose()?,
            identities,
            rules,
            cleanup_pending,
        };
        identity::directory::validate_directory(&new)?;
        identity::storage::write_directory_file(paths, &new)?;
        files::sync_dir(&identity::storage::identities_root(paths))?;
    }
    for record in &archive.identities {
        let id = plan.target(&record.id)?;
        let root = identity::storage::identities_root(paths).join(id);
        if !super::paths::ensure_beneath(&paths.data, &root, false)? {
            return Err(bad("browser-restore-incomplete"));
        }
        let owner = root.join(files::OWNER);
        if let Some(bytes) = files::read(&owner, 96)? {
            if bytes != plan.marker(id).as_bytes() {
                return Err(bad("browser-restore-collision"));
            }
            files::remove_file(&owner)?;
            files::sync_dir(&root)?;
        }
    }
    files::remove_file(&file)?;
    files::sync_dir(&paths.data)?;
    files::remove_file(&journal)?;
    files::sync_dir(&paths.data)
}
#[cfg(test)]
mod tests;
