//! Only a compact, Vault-wrapped record goes to Secret Service / Keychain /
//! Credential Manager. Business keys are not duplicated in application JSON.
use super::*;
use crate::storage::connection::Binding;
use serde::{Serialize, de::DeserializeOwned};
use zeroize::Zeroize;

const DEVICE: &str = "taomni.storage.device.v2";
const BUSINESS: &str = "taomni.storage.binding.v2";
const FILES: &str = "taomni.storage.v1";
fn legacy(files: bool) -> &'static str {
    if files { FILES } else { "taomni.dataset.v1" }
}
fn key_error(e: keyring::Error) -> String {
    match e {
        keyring::Error::NoEntry => "RECOVERY_MISSING",
        _ => "KEY_REQUIRED",
    }
    .into()
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Locker {
    pub key: DeviceKey,
    pub name: String,
    pub code: Option<String>,
    pub temporary: Option<DeviceKey>,
    pub check: Option<String>,
}
impl Drop for Locker {
    fn drop(&mut self) {
        self.code.zeroize();
    }
}
impl Locker {
    pub fn new(name: String, code: Option<String>) -> Result<Self> {
        let locker = Self {
            key: DeviceKey::generate()?,
            name,
            code,
            temporary: None,
            check: None,
        };
        locker.device(Uuid::new_v4()).validate()?;
        Ok(locker)
    }
    pub fn device(&self, id: Uuid) -> Device {
        Device {
            id,
            key: self.key.public.clone(),
            name: self.name.clone(),
            platform: std::env::consts::OS.into(),
        }
    }
    pub fn recovery(&self) -> Result<Recovery> {
        Recovery::parse(self.code.as_deref().ok_or("RECOVERY_MISSING")?)
    }
}

fn context(service: &str, profile: Uuid, b: &Binding) -> Result<Vec<u8>> {
    // The control folder is assigned after the guarded offline creation step.
    let dir = if service == DEVICE { "" } else { &b.folder };
    serde_json::to_vec(&(
        service,
        profile,
        b.id,
        &b.connection,
        &b.app_id,
        &b.tenant_key,
        &b.account_id,
        dir,
        b.managed,
    ))
    .map_err(|_| "INTEGRITY".into())
}

async fn write<T: Serialize + Sync>(
    app: &AppHandle,
    profile: Uuid,
    b: &Binding,
    service: &'static str,
    value: &T,
) -> Result<()> {
    let clear = Zeroizing::new(serde_json::to_vec(value).map_err(|_| "INTEGRITY")?);
    let aad = context(service, profile, b)?;
    let bytes = app
        .state::<AppState>()
        .core
        .vault
        .protect_storage(&aad, &clear)?;
    if bytes.len() > 2000 {
        return Err("LIMIT_EXCEEDED".into());
    }
    let readback = connection::keychain(service, profile, b.id, move |e| {
        e.set_secret(&bytes).map_err(key_error)?;
        e.get_secret().map_err(key_error)
    })
    .await?;
    let actual = app
        .state::<AppState>()
        .core
        .vault
        .unprotect_storage(&aad, &readback)?;
    if actual.as_slice() != clear.as_slice() {
        return Err("KEY_REQUIRED".into());
    }
    Ok(())
}
async fn read<T: DeserializeOwned>(
    app: &AppHandle,
    profile: Uuid,
    b: &Binding,
    service: &'static str,
) -> Result<T> {
    let vault = app.state::<AppState>().core.vault.clone();
    let session = vault.storage_session()?;
    let bytes = connection::keychain(service, profile, b.id, |e| {
        e.get_secret().map_err(key_error)
    })
    .await?;
    let clear = vault.unprotect_storage(&context(service, profile, b)?, &bytes)?;
    if vault.storage_session()? != session {
        return Err("VAULT_LOCKED".into());
    }
    serde_json::from_slice(&clear).map_err(|_| "KEY_REQUIRED".into())
}
async fn erase(service: &'static str, profile: Uuid, id: Uuid) -> Result<()> {
    connection::keychain(service, profile, id, |e| match e.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(_) => Err("CLEANUP_REQUIRED".into()),
    })
    .await
}
pub(super) async fn lock(
    app: &AppHandle,
    profile: Uuid,
    local: &Enrollment,
    locker: &Locker,
) -> Result<()> {
    write(app, profile, &local.binding, DEVICE, locker).await
}
pub(super) async fn unlock(app: &AppHandle, profile: Uuid, local: &Enrollment) -> Result<Locker> {
    read(app, profile, &local.binding, DEVICE).await
}
pub(super) async fn forget(profile: Uuid, id: Uuid) -> Result<()> {
    erase(DEVICE, profile, id).await
}

pub(in crate::storage) async fn load(
    app: &AppHandle,
    profile: Uuid,
    binding: &Binding,
    files: bool,
) -> Result<Zeroizing<String>> {
    if binding.managed.is_some() {
        return read::<String>(app, profile, binding, BUSINESS)
            .await
            .map(Zeroizing::new);
    }
    connection::keychain(legacy(files), profile, binding.id, |entry| {
        entry.get_password().map(Zeroizing::new).map_err(key_error)
    })
    .await
}
pub(in crate::storage) async fn save(
    app: &AppHandle,
    profile: Uuid,
    binding: &Binding,
    files: bool,
    value: &str,
) -> Result<()> {
    if binding.managed.is_some() {
        return write(app, profile, binding, BUSINESS, &value).await;
    }
    let value = Zeroizing::new(value.to_string());
    connection::keychain(legacy(files), profile, binding.id, move |entry| {
        entry.set_password(&value).map_err(key_error)
    })
    .await
}
pub(in crate::storage) async fn remove(
    profile: Uuid,
    binding: &Binding,
    files: bool,
) -> Result<()> {
    if binding.managed.is_some() {
        erase(legacy(files), profile, binding.id).await?;
        erase(BUSINESS, profile, binding.id).await
    } else {
        erase(legacy(files), profile, binding.id).await
    }
}
pub(super) async fn upgrade(
    access: &Access<'_>,
    settings: &mut Settings,
    item: &taomni_storage::managed::Item,
    store: Uuid,
    password: &str,
    auth: &Check,
) -> Result<()> {
    let files = item.scope == Scope::Files;
    let id = item.id;
    let binding = if files {
        settings.spaces.iter_mut().find(|b| b.id == id)
    } else {
        settings
            .datasets
            .iter_mut()
            .find(|d| d.space.id == id && Some(d.kind) == item.scope.dataset())
            .map(|d| &mut d.space)
    }
    .ok_or("NOT_FOUND")?;
    binding.check(access.conn()?)?;
    if binding.managed.is_some_and(|s| s != store)
        || binding.folder != item.folder
        || binding.protection != Protection::Encrypted
    {
        return Err("NAME_CONFLICT".into());
    }
    if binding.managed.is_none() {
        let app = access.app;
        let profile = access.profile;
        let old = load(app, profile, binding, files).await?;
        let value = if item.scope == Scope::Totp {
            // The signed owner rewraps the original code with its current
            // local epoch. Both grants must still work before switching.
            let state = app.state::<AppState>();
            access.check(auth)?;
            let code = crate::mfa::backend::recover_sync(
                &state,
                id,
                &old,
                Zeroizing::new(password.to_owned()),
            )
            .await?;
            if code.trim() != item.code.trim() {
                return Err("STALE_REVIEW".into());
            }
            access.check(auth)?;
            let wrapped = Zeroizing::new(
                crate::mfa::backend::pair_sync(
                    &state,
                    id,
                    &code,
                    Zeroizing::new(password.to_owned()),
                )
                .await?,
            );
            for grant in [&old, &wrapped] {
                crate::mfa::backend::sync(&state, id, grant, taomni_sync::Action::Status).await?;
            }
            wrapped
        } else {
            if old.trim() != item.code.trim() {
                return Err("STALE_REVIEW".into());
            }
            old
        };
        let mut next = binding.clone();
        next.managed = Some(store);
        access.check(auth)?;
        save(app, profile, &next, files, &value).await?;
        access.check(auth)?;
        *binding = next;
        settings.save(app)?;
    }
    // A cleanup retry never mints another host grant.
    access.check(auth)?;
    erase(legacy(files), access.profile, id).await
}

pub(super) async fn cleanup_pending(profile: Uuid, id: Uuid, files: bool) -> Result<bool> {
    connection::keychain(legacy(files), profile, id, |entry| {
        match entry.get_secret() {
            Ok(mut bytes) => {
                bytes.zeroize();
                Ok(true)
            }
            Err(keyring::Error::NoEntry) => Ok(false),
            Err(_) => Err("KEY_REQUIRED".into()),
        }
    })
    .await
}
