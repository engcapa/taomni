//! Creating a business space is restartable. Its independent random key is
//! Vault-sealed locally before the first remote write, never sent to the UI.
use super::*;
use std::path::PathBuf;

struct Draft {
    path: PathBuf,
    context: Vec<u8>,
}

impl Draft {
    fn new(app: &AppHandle, profile: Uuid, local: &Enrollment, scope: Scope) -> Result<Self> {
        let context = serde_json::to_vec(&(
            "taomni/add/2",
            profile,
            &local.binding,
            &local.parent,
            local.device,
            scope,
        ))
        .map_err(|_| "INTEGRITY")?;
        let path = connection::root(app)?.join(format!("add-{}.sealed", digest(&context)));
        Ok(Self { path, context })
    }
    fn read(&self, app: &AppHandle, scope: Scope) -> Result<Option<Item>> {
        let bytes = match std::fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("LOCAL_IO".into()),
        };
        let sealed: Vec<u8> = serde_json::from_slice(&bytes).map_err(|_| "INTEGRITY")?;
        let clear = app
            .state::<AppState>()
            .core
            .vault
            .unprotect_storage(&self.context, &sealed)?;
        let code = std::str::from_utf8(&clear).map_err(|_| "INTEGRITY")?;
        let id = match scope.dataset() {
            Some(kind) => Key::parse(kind, code)?.id,
            None => SpaceKey::parse(code).map_err(|_| "INTEGRITY")?.namespace(),
        };
        Ok(Some(Item {
            id,
            scope,
            folder: String::new(),
            code: code.to_owned(),
        }))
    }
    fn make(&self, app: &AppHandle, scope: Scope) -> Result<Item> {
        let code = match scope.dataset() {
            Some(kind) => Key::generate(kind)?,
            None => SpaceKey::generate()
                .map_err(|_| "LOCAL_IO")?
                .recovery_code(),
        };
        let sealed = app
            .state::<AppState>()
            .core
            .vault
            .protect_storage(&self.context, code.as_bytes())?;
        crate::backup::control::write_json(&self.path, &sealed).map_err(|_| "LOCAL_IO")?;
        let item = self.read(app, scope)?.ok_or("LOCAL_IO")?;
        if item.code != code.as_str() {
            return Err("INTEGRITY".into());
        }
        Ok(item)
    }
    fn finish(&self) -> Result<()> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err("CLEANUP_REQUIRED".into()),
        }
    }
}

fn ensure_available(settings: &Settings, scope: Scope, id: Uuid) -> Result<()> {
    if bindings(settings)
        .any(|(active, b, _)| b.id == id || (scope != Scope::Files && active == scope))
        || settings.stores.iter().any(|s| s.id() == id)
    {
        return Err("NAME_CONFLICT".into());
    }
    Ok(())
}

impl Access<'_> {
    pub(in crate::storage::security) async fn activate(
        &self,
        settings: &mut Settings,
        id: Uuid,
        source: std::result::Result<Scope, Uuid>,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let mut opened = self.open_store(settings, id).await?;
        let catalog = &mut opened.directory.catalog;
        let existing = match source {
            Ok(_) => None,
            Err(item) => Some(
                catalog
                    .items
                    .iter()
                    .find(|i| i.id == item)
                    .ok_or("NOT_FOUND")?
                    .clone(),
            ),
        };
        let scope = match source {
            Ok(scope) => scope,
            Err(_) => existing.as_ref().ok_or("NOT_FOUND")?.scope,
        };
        // A legacy host can keep synchronizing its V1 binding. It must not
        // initialize a managed space that it cannot subsequently recover.
        if scope == Scope::Totp {
            let host = self
                .app
                .state::<AppState>()
                .plugins
                .get("mfa")
                .ok_or("MFA_UNAVAILABLE")?;
            if host.state != crate::plugin::LifecycleState::Enabled {
                return Err("MFA_UNAVAILABLE".into());
            }
            if !semver::Version::parse(&host.manifest.version)
                .is_ok_and(|version| version >= semver::Version::new(0, 1, 6))
            {
                return Err("MFA_UPGRADE_REQUIRED".into());
            }
        }
        let draft = Draft::new(self.app, self.profile, &opened.local, scope)?;
        let mut pending = draft.read(self.app, scope)?;
        // A crash after settings.save but before removing the draft must not
        // create a second file space when the user retries the same operation.
        if let Some(candidate) = &pending
            && let Some(published) = catalog.items.iter().find(|i| i.id == candidate.id)
            && bound(settings, self.conn()?, id, published)?.is_some()
        {
            draft.finish()?;
            if existing.is_none() {
                return Ok(json!({"id":candidate.id}));
            }
            pending = None;
        }
        let (mut item, creating, publish) = if let Some(item) = existing {
            let resume = pending
                .as_ref()
                .is_some_and(|d| d.id == item.id && d.code == item.code);
            (item, resume, false)
        } else {
            let same = catalog
                .items
                .iter()
                .find(|item| item.scope == scope && scope != Scope::Files);
            if same.is_some_and(|i| pending.as_ref().is_none_or(|p| p.id != i.id)) {
                return Err("NAME_CONFLICT".into());
            }
            ensure_available(settings, scope, Uuid::nil())?;
            self.check(&auth)?;
            let mut item = match pending {
                Some(item) => item,
                None => draft.make(self.app, scope)?,
            };
            let published = catalog.items.iter().find(|old| old.id == item.id);
            if let Some(old) = published {
                if old.code != item.code || old.scope != scope {
                    return Err("NAME_CONFLICT".into());
                }
                item.folder.clone_from(&old.folder);
            }
            (item, true, published.is_none())
        };
        validate_code(scope, item.id, &item.code)?;
        ensure_available(settings, scope, item.id)?;
        if publish {
            let prefix = if scope == Scope::Files {
                "taomni-storage-v1"
            } else {
                "taomni-sync-v1"
            };
            let name = format!("{prefix}-{}", item.id.simple());
            self.check(&auth)?;
            item.folder = self
                .ensure_folder(settings, &opened.local.parent, &name)
                .await?;
            catalog.insert(item.clone())?;
        }

        // An add initializes only the empty descriptor. Existing encrypted
        // spaces are always opened, never initialized over missing history.
        if scope == Scope::Files {
            let objects = self.business_objects(settings, &item).await?;
            self.check(&auth)?;
            let files = self.file_store(objects, &item, publish).await?;
            files.catalog(self.ctx).await.map_err(|e| e.to_string())?;
        } else if publish {
            let objects = self.business_objects(settings, &item).await?;
            if !objects
                .list("s1-", self.ctx)
                .await
                .map_err(|e| e.to_string())?
                .is_empty()
            {
                return Err("NAME_CONFLICT".into());
            }
        }
        if publish {
            self.check(&auth)?;
            self.publish(settings, &mut opened, &auth).await?;
        }
        self.check(&auth)?;
        let result = if let Some(dataset) = scope.dataset() {
            // The owner builds the same unapproved review as a legacy bind.
            // No background worker may confirm the first merge.
            let command = datasets::Command::Bind {
                dataset,
                connection: self.connection.to_owned(),
                folder: item.folder.clone(),
                create: creating,
                code: item.code.clone(),
                password: Some(password.to_string()),
                managed: Some(id),
            };
            datasets::execute_checked(
                self.app,
                settings,
                self.config,
                self.profile,
                command,
                self.ctx,
                || self.check(&auth),
            )
            .await?
        } else {
            let binding = Binding {
                provider_id: None,
                id: item.id,
                folder: item.folder.clone(),
                protection: Protection::Encrypted,
                managed: Some(id),
                ..opened.local.binding.clone()
            };
            binding.check(self.conn()?)?;
            secrets::save(self.app, self.profile, &binding, true, &item.code).await?;
            self.check(&auth)?;
            settings.spaces.push(binding);
            settings.save(self.app)?;
            json!({"id":item.id})
        };
        if creating {
            draft.finish()?;
        }
        Ok(result)
    }
}
