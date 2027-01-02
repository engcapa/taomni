//! A draft is durable before any remote write. Recovery never creates a
//! replacement when it cannot authenticate an existing directory.
use super::*;

impl Enrollment {
    pub(super) fn pin(&mut self, head: &Commit) -> Result<()> {
        if self.id() != head.id || self.generation != head.generation {
            return Err("IDENTITY_CHANGED".into());
        }
        head.extends(self.revision, &self.hash)?;
        self.revision = head.revision();
        self.hash = head.hash()?;
        Ok(())
    }
}

impl Access<'_> {
    pub(super) fn enrolled(&self, settings: &Settings, id: Uuid) -> Result<Enrollment> {
        let local = settings
            .stores
            .iter()
            .find(|l| l.id() == id)
            .ok_or("NOT_FOUND")?;
        if local.binding.connection != self.connection {
            return Err("IDENTITY_CHANGED".into());
        }
        if let Ok(conn) = self.conn() {
            local.binding.check(conn)?;
        }
        Ok(local.clone())
    }
    pub(super) fn new_local(
        &self,
        parent: String,
        folder: String,
        id: Uuid,
        generation: u64,
        phase: &str,
    ) -> Result<Enrollment> {
        let c = self.conn()?;
        Ok(Enrollment {
            binding: Binding {
                provider_id: None,
                id,
                connection: self.connection.into(),
                app_id: c.app_id.clone(),
                account_id: c.account_id.clone(),
                tenant_key: c.tenant_key.clone(),
                folder,
                protection: Protection::Encrypted,
                managed: None,
            },
            parent,
            device: Uuid::new_v4(),
            generation,
            revision: 0,
            hash: String::new(),
            phase: phase.into(),
            pending: None,
            last_request: 0,
            receipt: None,
            decision_hash: None,
        })
    }
    pub(super) fn persist(&self, settings: &mut Settings, local: &Enrollment) -> Result<()> {
        if let Some(old) = settings.stores.iter_mut().find(|l| l.id() == local.id()) {
            old.binding.check(self.conn()?)?;
            if old.parent != local.parent {
                return Err("IDENTITY_CHANGED".into());
            }
            *old = local.clone();
        } else {
            if super::super::providers::occupied(settings, local.id()) {
                return Err("NAME_CONFLICT".into());
            }
            settings.stores.push(local.clone());
        }
        settings.save(self.app)
    }
    pub(super) async fn store_info(
        &self,
        local: Option<&Enrollment>,
        remote: &Remote,
        head: &Commit,
    ) -> Result<Value> {
        let mut pending = None;
        let mut device = None;
        if let Some(local) = local {
            if local.bound() {
                head.identity(local.device)?;
                device = Some(local.device);
            }
            if let Some(frame) = &local.pending
                && let Ok(locker) = secrets::unlock(self.app, self.profile, local).await
                && let Some(check) = locker.check.as_deref()
            {
                let mut ticket = pairing::ticket(&frame.route, check);
                if local.phase == "installing" {
                    ticket["installing"] = json!(true);
                }
                pending = Some(ticket);
            }
        }
        Ok(
            json!({"id":head.id,"folder":remote.folder,"generation":head.generation,"revision":head.revision(),
            "bound":device.is_some(),"device":device,"pending":pending,
            "devices":head.routes.iter().map(|(id,_)|id).collect::<Vec<_>>() }),
        )
    }
    fn draft(&self, settings: &Settings, parent: &str) -> Result<Option<Enrollment>> {
        let found = settings.stores.iter().find(|s| {
            s.parent == parent && s.binding.connection == self.connection && s.phase == "creating"
        });
        if let Some(found) = found {
            found.binding.check(self.conn()?)?;
        }
        Ok(found.cloned())
    }
    pub(super) async fn discover(&self, settings: &mut Settings, parent: &str) -> Result<Value> {
        let draft = self.draft(settings, parent)?;
        let mut stores = Vec::new();
        for remote in self.find(settings, parent).await? {
            if draft.as_ref().is_some_and(|d| d.id() == remote.id) {
                continue;
            }
            let local = if settings.stores.iter().any(|s| s.id() == remote.id) {
                let local = self.enrolled(settings, remote.id)?;
                if local.parent != parent {
                    return Err("IDENTITY_CHANGED".into());
                }
                Some(local)
            } else {
                None
            };
            let head = remote.current(local.as_ref(), self.ctx).await?;
            stores.push(self.store_info(local.as_ref(), &remote, &head).await?);
        }
        Ok(json!({"stores":stores,"draft":draft.map(|d|json!({"id":d.id()}))}))
    }
    pub(super) async fn prepare(
        &self,
        settings: &mut Settings,
        parent: String,
        password: Zeroizing<String>,
        name: String,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let draft = self.draft(settings, &parent)?;
        if settings.stores.iter().any(|s| {
            s.parent == parent && s.binding.connection == self.connection && s.phase != "creating"
        }) || self
            .find(settings, &parent)
            .await?
            .iter()
            .any(|r| !draft.as_ref().is_some_and(|d| d.id() == r.id))
        {
            return Err("STORAGE_EXISTS".into());
        }
        let key = if let Some(local) = draft {
            secrets::unlock(self.app, self.profile, &local)
                .await?
                .recovery()?
        } else {
            let key = Recovery::generate()?;
            let local =
                self.new_local(parent, String::new(), key.id, key.generation, "creating")?;
            let locker = Locker::new(name, Some(key.code().to_string()))?;
            self.check(&auth)?;
            secrets::lock(self.app, self.profile, &local, &locker).await?;
            self.persist(settings, &local)?;
            key
        };
        self.check(&auth)?;
        Ok(json!({"id":key.id,"code":key.code().as_str(),"ttl":30}))
    }
    pub(super) async fn create(
        &self,
        settings: &mut Settings,
        id: Uuid,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let mut local = self.enrolled(settings, id)?;
        if local.phase != "creating" {
            return Err("STORAGE_EXISTS".into());
        }
        let locker = secrets::unlock(self.app, self.profile, &local).await?;
        let key = locker.recovery()?;
        if key.id != id {
            return Err("WRONG_RECOVERY".into());
        }
        let folders = self.find(settings, &local.parent).await?;
        if folders.iter().any(|r| r.id != id) {
            return Err("STORAGE_EXISTS".into());
        }
        if local.binding.folder.is_empty() {
            self.check(&auth)?;
            let name = format!("{}{}", remote::PREFIX, id.simple());
            local.binding.folder = self.ensure_folder(settings, &local.parent, &name).await?;
            self.persist(settings, &local)?;
        } else if !folders.iter().any(|r| r.folder == local.binding.folder) {
            return Err("HISTORY_MISSING".into());
        }
        let remote = self
            .remote(settings, id, &local.parent, &local.binding.folder)
            .await?;
        let head = if let Some(head) = remote.latest(self.ctx).await? {
            remote.open(&key, &head, self.ctx).await?;
            head
        } else {
            let directory = Directory::create(locker.device(local.device))?;
            remote.commit(self, &auth, &directory, &key, None).await?
        };
        if head.identity(local.device)? != locker.key.public {
            return Err("ACCESS_REVOKED".into());
        }
        if self.find(settings, &local.parent).await?.len() != 1 {
            return Err("FORKED".into());
        }
        self.check(&auth)?;
        local.pin(&head)?;
        local.phase = "bound".into();
        self.persist(settings, &local)?;
        remote.clear();
        self.store_info(Some(&local), &remote, &head).await
    }
    pub(super) async fn recover(
        &self,
        settings: &mut Settings,
        parent: String,
        id: Uuid,
        code: Zeroizing<String>,
        password: Zeroizing<String>,
        name: String,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        let key = Recovery::parse(&code)?;
        if key.id != id {
            return Err("WRONG_RECOVERY".into());
        }
        let local = if settings.stores.iter().any(|s| s.id() == id) {
            let local = self.enrolled(settings, id)?;
            if !matches!(local.phase.as_str(), "recovering" | "closed") || local.parent != parent {
                return Err("STORAGE_EXISTS".into());
            }
            (local.phase != "closed").then_some(local)
        } else {
            None
        };
        let remote = self.locate(settings, &parent, id).await?;
        let head = remote.current(local.as_ref(), self.ctx).await?;
        let mut directory = remote.open(&key, &head, self.ctx).await?;
        let (mut local, locker) = if let Some(local) = local {
            let locker = secrets::unlock(self.app, self.profile, &local).await?;
            if locker.recovery()?.code() != key.code() {
                return Err("WRONG_RECOVERY".into());
            }
            (local, locker)
        } else {
            let mut local = self.new_local(
                parent,
                remote.folder.clone(),
                id,
                key.generation,
                "recovering",
            )?;
            local.pin(&head)?;
            let locker = Locker::new(name, Some(key.code().to_string()))?;
            self.check(&auth)?;
            secrets::lock(self.app, self.profile, &local, &locker).await?;
            self.persist(settings, &local)?;
            (local, locker)
        };
        let device = locker.device(local.device);
        let head = if directory.catalog.devices.contains(&device) {
            head
        } else {
            directory.catalog.register(device)?;
            remote
                .commit(self, &auth, &directory, &key, Some(&head))
                .await?
        };
        self.check(&auth)?;
        local.pin(&head)?;
        local.phase = "bound".into();
        self.persist(settings, &local)?;
        remote.clear();
        self.store_info(Some(&local), &remote, &head).await
    }
    pub(super) async fn detach(
        &self,
        settings: &mut Settings,
        id: Uuid,
        password: Zeroizing<String>,
    ) -> Result<Value> {
        let auth = self.recheck(&password).await?;
        self.enrolled(settings, id)?;
        if settings
            .spaces
            .iter()
            .chain(settings.datasets.iter().map(|d| &d.space))
            .any(|b| b.managed == Some(id))
        {
            return Err("BINDINGS_ACTIVE".into());
        }
        self.check(&auth)?;
        secrets::forget(self.profile, id).await?;
        settings.stores.retain(|s| s.id() != id);
        settings.save(self.app)?;
        Ok(json!({"detached":true}))
    }
}
