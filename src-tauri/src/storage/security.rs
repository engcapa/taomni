//! Native-only recovery. A password authorizes the current typed request,
//! window and Vault session. No reusable proof or cross-window token is exported.
use super::{Settings, StorageJobs, connection, datasets};
use crate::backup::model::{ControlConfig, FeishuConnection};
use crate::state::AppState;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use taomni_storage::{Context, SpaceKey};
use taomni_sync::{Key, Kind, Result};
use tauri::{AppHandle, Manager, WebviewWindow};
use uuid::Uuid;
use zeroize::Zeroizing;

use connection::Binding;
use remote::Remote;
use secrets::Locker;
use serde::Serialize;
use taomni_storage::managed::{
    Commit, Device, DeviceKey, Directory, Frame, Message, Publication, Recovery, Route, Scope,
    digest,
};
use taomni_storage::{ObjectStore, Protection};
mod backup;
mod business;
pub(super) mod gate;
mod lifecycle;
mod pairing;
mod remote;
pub(super) mod secrets;

trait ScopeKind {
    fn dataset(self) -> Option<Kind>;
}
impl ScopeKind for Scope {
    fn dataset(self) -> Option<Kind> {
        match self {
            Self::Notes => Some(Kind::Notes),
            Self::Totp => Some(Kind::Totp),
            Self::Files => None,
        }
    }
}
#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct Enrollment {
    pub binding: Binding,
    pub parent: String,
    pub device: Uuid,
    pub generation: u64,
    pub revision: usize,
    pub hash: String,
    pub phase: String,
    pub pending: Option<Frame>,
    #[serde(default)]
    pub last_request: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receipt: Option<Frame>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_hash: Option<String>,
}
impl Enrollment {
    fn bound(&self) -> bool {
        self.phase == "bound"
    }
    fn id(&self) -> Uuid {
        self.binding.id
    }
}
struct Opened {
    local: Enrollment,
    directory: Directory,
    head: Commit,
    locker: Locker,
    remote: Remote,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(crate) enum Command {
    Reveal {
        scope: String,
        id: Uuid,
        password: String,
    },
    Discover {
        parent: String,
    },
    Prepare {
        parent: String,
        password: String,
        name: String,
    },
    Create {
        id: Uuid,
        password: String,
    },
    Recover {
        parent: String,
        id: Uuid,
        code: String,
        password: String,
        name: String,
    },
    Export {
        id: Uuid,
        password: String,
        passphrase: String,
    },
    InspectFile {
        password: String,
        passphrase: String,
    },
    RecoverFile {
        parent: String,
        id: Uuid,
        password: String,
        passphrase: String,
        name: String,
    },
    Request {
        parent: String,
        id: Uuid,
        receiver: Uuid,
        name: String,
        password: String,
    },
    CancelRequest {
        parent: String,
        id: Uuid,
        request: Uuid,
    },
    Requests {
        id: Uuid,
    },
    Decide {
        id: Uuid,
        request: Uuid,
        check: String,
        approve: bool,
        password: String,
    },
    Receive {
        parent: String,
        id: Uuid,
        request: Uuid,
        check: String,
        password: String,
    },
    Catalog {
        id: Uuid,
    },
    Migrate {
        id: Uuid,
        items: Vec<Uuid>,
        password: String,
        proof: Option<String>,
    },
    Add {
        id: Uuid,
        scope: Scope,
        password: String,
    },
    Enable {
        id: Uuid,
        item: Uuid,
        password: String,
    },
    Detach {
        id: Uuid,
        password: String,
    },
}

pub(super) struct Access<'a> {
    pub app: &'a AppHandle,
    pub window: &'a WebviewWindow,
    pub config: &'a ControlConfig,
    pub profile: Uuid,
    pub connection: &'a str,
    pub ctx: &'a Context,
}
struct Check {
    epoch: u64,
    session: Uuid,
    deadline: Instant,
}

impl Access<'_> {
    fn conn(&self) -> Result<&FeishuConnection> {
        self.config
            .connections
            .iter()
            .find(|c| c.id == self.connection && !c.account_id.is_empty())
            .ok_or_else(|| "AUTH_REQUIRED".into())
    }
    async fn recheck(&self, password: &str) -> Result<Check> {
        let epoch = self.app.state::<StorageJobs>().prompt_epoch();
        let deadline = Instant::now() + Duration::from_secs(30);
        super::admit(self.app, self.window)?;
        if !self.window.is_focused().unwrap_or(false) {
            return Err("AUTH_EXPIRED".into());
        }
        let vault = self.app.state::<AppState>().core.vault.clone();
        let password = Zeroizing::new(password.to_owned());
        let session =
            tauri::async_runtime::spawn_blocking(move || vault.verify_storage_password(&password))
                .await
                .map_err(|_| "LOCAL_IO")??;
        let proof = Check {
            epoch,
            session,
            deadline,
        };
        self.check(&proof)?;
        Ok(proof)
    }
    fn check(&self, proof: &Check) -> Result<()> {
        self.ctx.check().map_err(|e| e.to_string())?;
        super::admit(self.app, self.window)?;
        if Instant::now() >= proof.deadline
            || !self.window.is_focused().unwrap_or(false)
            || self.app.state::<StorageJobs>().prompt_epoch() != proof.epoch
            || self.app.state::<AppState>().core.vault.storage_session()? != proof.session
        {
            return Err("AUTH_EXPIRED".into());
        }
        Ok(())
    }

    fn item<'a>(
        &self,
        settings: &'a Settings,
        scope: Scope,
        id: Uuid,
    ) -> Result<&'a connection::Binding> {
        let binding = match scope.dataset() {
            None => settings.spaces.iter().find(|b| b.id == id),
            Some(kind) => settings
                .datasets
                .iter()
                .find(|d| d.kind == kind && d.space.id == id)
                .map(|d| &d.space),
        }
        .ok_or("NOT_FOUND")?;
        if binding.connection != self.connection {
            return Err("IDENTITY_CHANGED".into());
        }
        if let Ok(conn) = self.conn() {
            binding.check(conn)?;
        }
        Ok(binding)
    }

    async fn original(
        &self,
        settings: &Settings,
        scope: Scope,
        id: Uuid,
        password: &str,
    ) -> Result<Zeroizing<String>> {
        let binding = self.item(settings, scope, id)?;
        let local = secrets::load(self.app, self.profile, binding, scope == Scope::Files).await?;
        let code = if scope == Scope::Totp {
            crate::mfa::backend::recover_sync(
                &self.app.state::<AppState>(),
                id,
                &local,
                Zeroizing::new(password.to_owned()),
            )
            .await?
        } else {
            local
        };
        validate_code(scope, id, &code)?;
        Ok(code)
    }

    pub(super) async fn execute(&self, settings: &mut Settings, action: Command) -> Result<Value> {
        use Command::*;
        let z = Zeroizing::new;
        match action {
            Reveal {
                scope,
                id,
                password,
            } => {
                let password = Zeroizing::new(password);
                let auth = self.recheck(&password).await?;
                let code = if scope == "store" {
                    let local = self.enrolled(settings, id)?;
                    if !local.bound() {
                        return Err("NOT_FOUND".into());
                    }
                    let key = secrets::unlock(self.app, self.profile, &local)
                        .await?
                        .recovery()?;
                    if key.id != id || key.generation != local.generation {
                        return Err("KEY_REQUIRED".into());
                    }
                    key.code()
                } else {
                    let scope = serde_json::from_value(Value::String(scope))
                        .map_err(|_| "INVALID_INPUT")?;
                    self.original(settings, scope, id, &password).await?
                };
                self.check(&auth)?;
                Ok(json!({"id":id,"code":code.as_str(),"ttl":30}))
            }
            Discover { parent } => self.discover(settings, &parent).await,
            Prepare {
                parent,
                password,
                name,
            } => self.prepare(settings, parent, z(password), name).await,
            Create { id, password } => self.create(settings, id, z(password)).await,
            Recover {
                parent,
                id,
                code,
                password,
                name,
            } => {
                self.recover(settings, parent, id, z(code), z(password), name)
                    .await
            }
            Export {
                id,
                password,
                passphrase,
            } => {
                self.export_file(settings, id, z(password), z(passphrase))
                    .await
            }
            InspectFile {
                password,
                passphrase,
            } => {
                let key = self.read_file(&z(password), z(passphrase)).await?;
                Ok(json!({"id":key.id,"generation":key.generation}))
            }
            RecoverFile {
                parent,
                id,
                password,
                passphrase,
                name,
            } => {
                let password = z(password);
                let key = self.read_file(&password, z(passphrase)).await?;
                self.recover(settings, parent, id, key.code(), password, name)
                    .await
            }
            Request {
                parent,
                id,
                receiver,
                name,
                password,
            } => {
                self.request(settings, parent, id, receiver, name, z(password))
                    .await
            }
            CancelRequest {
                parent,
                id,
                request,
            } => self.cancel_request(settings, &parent, id, request).await,
            Requests { id } => self.requests(settings, id).await,
            Decide {
                id,
                request,
                check,
                approve,
                password,
            } => {
                self.decide(settings, id, request, &check, approve, z(password))
                    .await
            }
            Receive {
                parent,
                id,
                request,
                check,
                password,
            } => {
                self.receive(settings, &parent, id, request, &check, z(password))
                    .await
            }
            Catalog { id } => self.catalog(settings, id).await,
            Migrate {
                id,
                items,
                password,
                proof,
            } => self.migrate(settings, id, items, z(password), proof).await,
            Add {
                id,
                scope,
                password,
            } => self.activate(settings, id, Ok(scope), z(password)).await,
            Enable { id, item, password } => {
                self.activate(settings, id, Err(item), z(password)).await
            }
            Detach { id, password } => self.detach(settings, id, z(password)).await,
        }
    }
}

fn validate_code(scope: Scope, id: Uuid, code: &str) -> Result<()> {
    let actual = match scope.dataset() {
        Some(kind) => Key::parse(kind, code)?.id,
        None => SpaceKey::parse(code).map_err(|_| "INVALID")?.namespace(),
    };
    if id != actual {
        return Err("KEY_REQUIRED".into());
    }
    Ok(())
}

#[test]
fn previous_codes_keep_their_exact_space_and_type() {
    for (scope, kind) in [(Scope::Notes, Kind::Notes), (Scope::Totp, Kind::Totp)] {
        let code = Key::generate(kind).unwrap();
        let id = Key::parse(kind, &code).unwrap().id;
        validate_code(scope, id, &code).unwrap();
        assert!(validate_code(scope, Uuid::new_v4(), &code).is_err());
        for other in [Scope::Files, Scope::Notes, Scope::Totp] {
            if scope != other {
                assert!(validate_code(other, id, &code).is_err());
            }
        }
    }
    let file = SpaceKey::generate().unwrap();
    validate_code(Scope::Files, file.namespace(), &file.recovery_code()).unwrap();
    assert!(validate_code(Scope::Notes, file.namespace(), &file.recovery_code()).is_err());
}
