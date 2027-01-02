//! Reread exactly the selected old grants, remote versions and local queues
//! before publishing. The second password check never substitutes for preview.
use super::*;

fn selected(
    settings: &Settings,
    store: Uuid,
    id: Uuid,
    conn: &FeishuConnection,
) -> Result<(Scope, Binding)> {
    let mut list = bindings(settings).filter(|(_, b, _)| b.id == id);
    let (scope, binding, _) = list.next().ok_or("NOT_FOUND")?;
    if list.next().is_some() || binding.managed.is_some_and(|s| s != store) {
        return Err("NAME_CONFLICT".into());
    }
    binding.check(conn)?;
    if binding.protection == Protection::Original {
        return Err("ORIGINAL_REQUIRES_COPY".into());
    }
    Ok((scope, binding.clone()))
}

fn include(
    catalog: &mut taomni_storage::managed::Catalog,
    item: Item,
    managed: bool,
) -> Result<bool> {
    if let Some(old) = catalog.items.iter().find(|i| i.id == item.id) {
        if old.scope != item.scope
            || old.folder != item.folder
            || old.code.trim() != item.code.trim()
        {
            return Err("NAME_CONFLICT".into());
        }
        return Ok(false);
    }
    if managed {
        return Err("HISTORY_MISSING".into());
    }
    catalog.insert(item)?;
    Ok(true)
}

impl Access<'_> {
    async fn inspect_files(
        &self,
        item: &Item,
        objects: ObjectStore,
    ) -> Result<(usize, usize, String)> {
        let store = self.file_store(objects, item, false).await?;
        // catalog authenticates *all* encrypted revision envelopes, validates
        // their predecessor chains and checks every referenced payload exists.
        let catalog = store.catalog(self.ctx).await.map_err(|e| e.to_string())?;
        let versions: BTreeSet<_> = catalog
            .objects()
            .flat_map(|object| {
                catalog
                    .history(object, 0, usize::MAX)
                    .into_iter()
                    .map(|v| v.id)
            })
            .collect();
        let drafts: BTreeSet<_> = store
            .pending()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|v| v.id)
            .collect();
        let bytes = serde_json::to_vec(&(&versions, &drafts)).map_err(|_| "INTEGRITY")?;
        Ok((versions.len(), drafts.len(), digest(&bytes)))
    }

    fn migration_proof(&self, context: &[u8], proof: Option<String>) -> Result<(String, bool)> {
        let vault = self.app.state::<AppState>().core.vault.clone();
        let now = chrono::Utc::now().timestamp_millis();
        if let Some(proof) = proof {
            let stale = "STALE_REVIEW";
            if proof.len() > 256 {
                return Err(stale.into());
            }
            let bytes = hex::decode(&proof).map_err(|_| stale)?;
            let issued = vault
                .unprotect_storage(context, &bytes)
                .map_err(|_| stale)?;
            let time = i64::from_be_bytes(issued.as_slice().try_into().map_err(|_| stale)?);
            if !(0..=600_000).contains(&now.saturating_sub(time)) {
                return Err(stale.into());
            }
            Ok((proof, true))
        } else {
            let bytes = vault.protect_storage(context, &now.to_be_bytes())?;
            Ok((hex::encode(bytes), false))
        }
    }

    pub(in crate::storage::security) async fn migrate(
        &self,
        settings: &mut Settings,
        id: Uuid,
        items: Vec<Uuid>,
        password: Zeroizing<String>,
        proof: Option<String>,
    ) -> Result<Value> {
        // Inspecting multiple histories takes multiple Drive round trips. Only
        // this request may run longer; focus and the Vault session stay pinned.
        let mut auth = self.recheck(&password).await?;
        auth.deadline = Instant::now() + Duration::from_secs(5 * 60);
        let count = items.len();
        let ids: BTreeSet<_> = items.into_iter().collect();
        if count == 0 || count > 256 || ids.len() != count {
            return Err("INVALID_INPUT".into());
        }
        let mut opened = self.open_store(settings, id).await?;
        let mut versions = 0;
        let mut pending = 0;
        let mut changed = false;
        let mut sources = Vec::new();
        for source in ids {
            self.check(&auth)?;
            let (scope, binding) = selected(settings, id, source, self.conn()?)?;
            let code = self.original(settings, scope, source, &password).await?;
            let item = Item {
                id: source,
                scope,
                folder: binding.folder.clone(),
                code: code.to_string(),
            };
            let objects = self.business_objects(settings, &item).await?;
            let (history, queue, basis) = if scope == Scope::Files {
                self.inspect_files(&item, objects).await?
            } else {
                let dataset = settings
                    .datasets
                    .iter()
                    .find(|d| d.space.id == source)
                    .ok_or("NOT_FOUND")?;
                datasets::inspect(
                    self.app,
                    self.profile,
                    dataset,
                    &objects,
                    self.ctx,
                    auth.session,
                )
                .await?
            };
            versions += history;
            pending += queue;
            changed |= include(
                &mut opened.directory.catalog,
                item,
                binding.managed.is_some(),
            )?;
            sources.push((scope, binding, basis, digest(code.as_bytes())));
        }
        let context = serde_json::to_vec(&(
            "taomni/migrate/2",
            self.profile,
            self.window.label(),
            auth.session,
            &opened.local.binding,
            opened.local.device,
            opened.head.hash()?,
            &sources,
        ))
        .map_err(|_| "INTEGRITY")?;
        self.check(&auth)?;
        let (proof, committed) = self.migration_proof(&context, proof)?;
        if committed {
            if changed {
                self.publish(settings, &mut opened, &auth).await?;
            }
            // Publish and reread before switching any local reference. If one
            // credential service fails, the same remote item is reusable.
            for (scope, binding, _, _) in sources {
                self.check(&auth)?;
                let item = opened
                    .directory
                    .catalog
                    .items
                    .iter()
                    .find(|i| i.id == binding.id && i.scope == scope)
                    .ok_or("INTEGRITY")?;
                secrets::upgrade(self, settings, item, id, &password, &auth).await?;
            }
        }
        Ok(
            json!({"proof":proof,"count":count,"versions":versions,"pending":pending,"committed":committed}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_storage::managed::Catalog;

    fn fixture() -> (FeishuConnection, Binding) {
        let conn = FeishuConnection {
            provider_id: None,
            id: "test-connection".into(),
            app_id: "test-app".into(),
            account_id: "test-account".into(),
            tenant_key: "test-tenant".into(),
            label: String::new(),
            origin: String::new(),
            account_name: String::new(),
            auth_protocol_version: 1,
            scope_manifest_version: 1,
            registration_pending: false,
        };
        let binding = Binding {
            provider_id: None,
            id: Uuid::new_v4(),
            connection: conn.id.clone(),
            app_id: conn.app_id.clone(),
            account_id: conn.account_id.clone(),
            tenant_key: conn.tenant_key.clone(),
            folder: "original-folder".into(),
            protection: Protection::Encrypted,
            managed: None,
        };
        (conn, binding)
    }

    #[test]
    fn selected_requires_the_exact_legacy_binding_and_never_relabels_originals() {
        let (conn, binding) = fixture();
        let id = binding.id;
        let target = Uuid::new_v4();
        let mut settings = Settings {
            spaces: vec![binding.clone()],
            ..Default::default()
        };
        assert_eq!(
            selected(&settings, target, id, &conn).unwrap().0,
            Scope::Files
        );
        assert_eq!(
            selected(&settings, target, Uuid::new_v4(), &conn)
                .err()
                .unwrap(),
            "NOT_FOUND"
        );
        settings.spaces[0].protection = Protection::Original;
        assert_eq!(
            selected(&settings, target, id, &conn).err().unwrap(),
            "ORIGINAL_REQUIRES_COPY"
        );
        settings.spaces[0].protection = Protection::Encrypted;
        settings.spaces[0].managed = Some(Uuid::new_v4());
        assert_eq!(
            selected(&settings, target, id, &conn).err().unwrap(),
            "NAME_CONFLICT"
        );
        settings.spaces[0].managed = None;
        settings.spaces[0].account_id = "changed".into();
        assert_eq!(
            selected(&settings, target, id, &conn).err().unwrap(),
            "IDENTITY_CHANGED"
        );
        settings.spaces[0] = binding.clone();
        settings.spaces.push(binding);
        assert_eq!(
            selected(&settings, target, id, &conn).err().unwrap(),
            "NAME_CONFLICT"
        );
    }

    #[test]
    fn second_device_reuses_a_published_key_without_replacing_its_checkpoint() {
        let (conn, mut binding) = fixture();
        let code = Key::generate(Kind::Totp).unwrap();
        binding.id = Key::parse(Kind::Totp, &code).unwrap().id;
        let item = Item {
            id: binding.id,
            scope: Scope::Totp,
            folder: binding.folder.clone(),
            code: code.to_string(),
        };
        let mut settings = Settings {
            datasets: vec![datasets::Dataset {
                kind: Kind::Totp,
                space: binding.clone(),
                creating: false,
                confirmed: true,
                automatic: true,
                recovering: true,
            }],
            ..Default::default()
        };
        let mut catalog = Catalog {
            devices: Vec::new(),
            items: Vec::new(),
        };
        let store = Uuid::new_v4();
        assert!(include(&mut catalog, item.clone(), false).unwrap());
        assert!(!include(&mut catalog, item.clone(), false).unwrap());
        assert_eq!(bound(&settings, &conn, store, &item).unwrap(), None);
        let mut wrong = item.clone();
        wrong.folder = "another-folder".into();
        assert!(include(&mut catalog, wrong, false).is_err());
        let mut wrong = item.clone();
        wrong.code = Key::generate(Kind::Totp).unwrap().to_string();
        assert!(include(&mut catalog, wrong, false).is_err());
        assert_eq!(catalog.items.len(), 1);
        settings.datasets[0].space.managed = Some(store);
        assert_eq!(bound(&settings, &conn, store, &item).unwrap(), Some(true));
        assert!(settings.datasets[0].automatic && settings.datasets[0].recovering);
        assert!(bound(&settings, &conn, Uuid::new_v4(), &item).is_err());
        let output = view(item.id, item.scope, &item.folder, true, false, true);
        assert_eq!(output.as_object().unwrap().len(), 6);
        assert!(!output.to_string().contains(code.as_str()));
        assert!(
            !serde_json::to_string(&settings)
                .unwrap()
                .contains(code.as_str())
        );
    }
}
