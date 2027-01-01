//! The managed directory references existing immutable business spaces. It
//! never contains records or an approval to publish local business data.
use super::*;
use std::collections::BTreeSet;
use taomni_storage::{VersionedStore, managed::Item};

mod activation;
mod migration;

fn bindings(settings: &Settings) -> impl Iterator<Item = (Scope, &Binding, bool)> {
    settings
        .datasets
        .iter()
        .map(|d| {
            let scope = match d.kind {
                Kind::Notes => Scope::Notes,
                Kind::Totp => Scope::Totp,
            };
            (scope, &d.space, d.confirmed)
        })
        .chain(settings.spaces.iter().map(|b| (Scope::Files, b, true)))
}

fn view(
    id: Uuid,
    scope: Scope,
    folder: &str,
    enabled: bool,
    original: bool,
    confirmed: bool,
) -> Value {
    // Never serialize Item or Device to the renderer. Both are private records.
    json!({"id":id,"scope":scope,"folder":folder,"enabled":enabled,
           "original":original,"confirmed":confirmed})
}

fn bound(
    settings: &Settings,
    conn: &FeishuConnection,
    store: Uuid,
    item: &Item,
) -> Result<Option<bool>> {
    let mut matching = bindings(settings).filter(|(_, b, _)| b.id == item.id);
    let Some((scope, b, confirmed)) = matching.next() else {
        return Ok(None);
    };
    if matching.next().is_some()
        || scope != item.scope
        || b.folder != item.folder
        || b.managed.is_some_and(|id| id != store)
        || b.protection != Protection::Encrypted
    {
        return Err("NAME_CONFLICT".into());
    }
    b.check(conn)?;
    // The remote commit can precede the local credential switch. Keep such
    // bindings in the explicit migration list so the user can resume it.
    Ok(b.managed.map(|_| confirmed))
}

impl Access<'_> {
    pub(super) async fn catalog(&self, settings: &mut Settings, id: Uuid) -> Result<Value> {
        let opened = self.open_store(settings, id).await?;
        let catalog = &opened.directory.catalog;
        let conn = self.conn()?;
        let mut items = Vec::new();
        for item in &catalog.items {
            validate_code(item.scope, item.id, &item.code)?;
            let local = bound(settings, conn, id, item)?;
            items.push(view(
                item.id,
                item.scope,
                &item.folder,
                local.is_some(),
                false,
                local.unwrap_or(false),
            ));
        }
        let mut available = Vec::new();
        for (scope, b, confirmed) in bindings(settings) {
            if b.connection != self.connection || b.managed.is_some_and(|store| store != id) {
                continue;
            }
            b.check(conn)?;
            if b.managed.is_some()
                && !secrets::cleanup_pending(self.profile, b.id, scope == Scope::Files).await?
            {
                continue;
            }
            available.push(view(
                b.id,
                scope,
                &b.folder,
                true,
                b.protection == Protection::Original,
                confirmed,
            ));
        }
        let devices: Vec<_> = catalog
            .devices
            .iter()
            .map(|d| json!({"id":d.id,"name":d.name,"platform":d.platform}))
            .collect();
        Ok(
            json!({"items":items,"available":available,"devices":devices,"self":opened.local.device}),
        )
    }

    async fn business_objects(&self, settings: &Settings, item: &Item) -> Result<ObjectStore> {
        let drive =
            connection::drive(self.app, &settings.proxy, self.conn()?, &item.folder).await?;
        connection::objects(self.app, drive, item.id).await
    }

    async fn file_store(
        &self,
        objects: ObjectStore,
        item: &Item,
        create: bool,
    ) -> Result<VersionedStore> {
        let key = SpaceKey::parse(&item.code).map_err(|_| "KEY_REQUIRED")?;
        if key.namespace() != item.id {
            return Err("KEY_REQUIRED".into());
        }
        let store = if create {
            VersionedStore::create(objects, key, Protection::Encrypted, self.profile, self.ctx)
                .await
        } else {
            VersionedStore::open(objects, key, self.profile, self.ctx).await
        }
        .map_err(|e| e.to_string())?;
        if store.protection() != Protection::Encrypted {
            return Err("ORIGINAL_REQUIRES_COPY".into());
        }
        Ok(store)
    }
}
