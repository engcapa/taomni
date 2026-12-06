use crate::import::{MAX_BYTES, import_to_mspdi};
use crate::mpp_export::{MAX_MPP_BYTES, export_mpp};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::collections::{HashMap, hash_map::Entry};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{Operation, PluginHandler};
use uuid::Uuid;

const CHUNK_BYTES: usize = 768 * 1024;
const MAX_OPEN: usize = 4;
const TRANSFER_IDLE: Duration = Duration::from_secs(40);
const RESULT_IDLE: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub struct Projects {
    sessions: Mutex<HashMap<Uuid, Session>>,
}

struct Session {
    touched: Instant,
    state: State,
}

enum State {
    Upload { size: usize, bytes: Vec<u8> },
    Converting(Weak<()>),
    Ready(Vec<u8>),
}

impl Session {
    fn retained(&self, now: Instant) -> bool {
        let idle = now.saturating_duration_since(self.touched);
        match &self.state {
            State::Upload { .. } => idle < TRANSFER_IDLE,
            State::Converting(owner) => owner.strong_count() > 0,
            State::Ready(_) => idle < RESULT_IDLE,
        }
    }
}

#[derive(Deserialize)]
struct Identity {
    id: Uuid,
}

#[derive(Deserialize)]
struct Begin {
    id: Uuid,
    size: usize,
}

#[derive(Deserialize)]
struct Offset {
    id: Uuid,
    offset: usize,
}

#[derive(Deserialize)]
struct Append {
    #[serde(flatten)]
    position: Offset,
    data: String,
}

fn invalid(message: impl ToString) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, message.to_string())
}

fn request<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    serde_json::from_value(params.unwrap_or(Value::Null)).map_err(invalid)
}

fn expired() -> RpcError {
    invalid("This Project import expired. Reopen the file to try again.")
}

fn check_output_size(size: usize, export: bool) -> Result<(), RpcError> {
    let limit = if export { MAX_MPP_BYTES } else { MAX_BYTES };
    if size > limit {
        return Err(invalid("Project output is too large"));
    }
    Ok(())
}

impl Projects {
    fn sessions(&self) -> Result<MutexGuard<'_, HashMap<Uuid, Session>>, RpcError> {
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| RpcError::from_code(ErrorCode::InternalError))?;
        let now = Instant::now();
        sessions.retain(|_, session| session.retained(now));
        Ok(sessions)
    }

    fn convert(&self, operation: &Operation, id: Uuid, export: bool) -> Result<Value, RpcError> {
        let generation = Arc::new(());
        let bytes = {
            let mut sessions = self.sessions()?;
            let session = sessions.get_mut(&id).ok_or_else(expired)?;
            let State::Upload { size, bytes } = &mut session.state else {
                return Err(invalid("Project import is already running or complete"));
            };
            if bytes.len() != *size {
                return Err(invalid("An incomplete Project file was received"));
            }
            let bytes = std::mem::take(bytes);
            session.state = State::Converting(Arc::downgrade(&generation));
            session.touched = Instant::now();
            bytes
        };
        let check = || operation.check_current().map_err(|error| error.message);
        let converted = if export {
            export_mpp(&bytes, check)
        } else {
            import_to_mspdi(&bytes, check)
        };
        let mut sessions = self.sessions()?;
        let owner = Arc::downgrade(&generation);
        let same_import = |session: &Session| matches!(&session.state, State::Converting(current) if Weak::ptr_eq(current, &owner));
        let result = operation
            .check_current()
            .and_then(|()| converted.map_err(invalid));
        match result {
            Ok(bytes) => {
                let session = sessions
                    .get_mut(&id)
                    .filter(|session| same_import(session))
                    .ok_or_else(expired)?;
                let size = bytes.len();
                if let Err(error) = check_output_size(size, export) {
                    sessions.remove(&id);
                    return Err(error);
                }
                session.state = State::Ready(bytes);
                session.touched = Instant::now();
                Ok(json!({ "size": size }))
            }
            Err(error) => {
                if sessions.get(&id).is_some_and(same_import) {
                    sessions.remove(&id);
                }
                Err(error)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_and_export_enforce_their_own_result_limits() {
        assert!(check_output_size(MAX_MPP_BYTES, true).is_ok());
        assert!(check_output_size(MAX_MPP_BYTES + 1, true).is_err());
        assert!(check_output_size(MAX_MPP_BYTES + 1, false).is_ok());
        assert!(check_output_size(MAX_BYTES, false).is_ok());
        assert!(check_output_size(MAX_BYTES + 1, false).is_err());
    }

    #[test]
    fn imports_an_exchange_schedule_whose_notes_expand_past_32_mib() {
        let template =
            include_bytes!("../../../../qa-ui-auto-tests/fixtures/taoffice/exchange-de.mpx");
        let note = b"71;Test Task Notes";
        let offset = template
            .windows(note.len())
            .position(|bytes| bytes == note)
            .unwrap()
            + note.len();
        let mut input = template[..offset].to_vec();
        input.resize(offset + (7 << 20), b'&');
        input.extend_from_slice(&template[offset..]);

        let xml = import_to_mspdi(&input, || Ok(())).unwrap();
        assert!(xml.len() > MAX_MPP_BYTES);
        assert!(check_output_size(xml.len(), false).is_ok());
    }

    #[test]
    fn expires_abandoned_uploads_and_retains_live_conversion_results() {
        let now = Instant::now();
        let mut session = Session {
            touched: now,
            state: State::Upload {
                size: 1,
                bytes: vec![1],
            },
        };
        assert!(session.retained(now + TRANSFER_IDLE - Duration::from_secs(1)));
        assert!(!session.retained(now + TRANSFER_IDLE));
        let owner = Arc::new(());
        session.state = State::Converting(Arc::downgrade(&owner));
        assert!(session.retained(now + RESULT_IDLE));
        drop(owner);
        assert!(!session.retained(now));

        session.state = State::Ready(vec![1]);
        assert!(session.retained(now + TRANSFER_IDLE));
        assert!(!session.retained(now + RESULT_IDLE));
    }
}

impl PluginHandler for Projects {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        operation.check_current()?;
        if matches!(method, "project/convert" | "project/export-mpp") {
            return self.convert(
                operation,
                request::<Identity>(params)?.id,
                method == "project/export-mpp",
            );
        }
        let mut sessions = self.sessions()?;
        match method {
            "project/begin" => {
                let Begin { id, size } = request(params)?;
                if size == 0 || size > MAX_BYTES {
                    return Err(invalid("Project previews are limited to 512 MiB"));
                }
                if sessions.len() >= MAX_OPEN {
                    return Err(invalid(
                        "Other Project imports are already in progress. Try again shortly.",
                    ));
                }
                let Entry::Vacant(slot) = sessions.entry(id) else {
                    return Err(invalid("Project import already exists"));
                };
                slot.insert(Session {
                    touched: Instant::now(),
                    state: State::Upload {
                        size,
                        bytes: Vec::new(),
                    },
                });
            }
            "project/append" => {
                let Append {
                    position: Offset { id, offset },
                    data,
                } = request(params)?;
                let session = sessions.get_mut(&id).ok_or_else(expired)?;
                let State::Upload { size, bytes } = &mut session.state else {
                    return Err(invalid("Project import is already running or complete"));
                };
                if offset != bytes.len() || data.len() > CHUNK_BYTES.div_ceil(3) * 4 {
                    return Err(invalid("Project transfer is out of sequence"));
                }
                let block = STANDARD.decode(data).map_err(invalid)?;
                if block.is_empty() || block.len() > CHUNK_BYTES || block.len() > *size - offset {
                    return Err(invalid("Invalid Project transfer block"));
                }
                bytes.extend(block);
                session.touched = Instant::now();
            }
            "project/read" => {
                let Offset { id, offset } = request(params)?;
                let session = sessions.get_mut(&id).ok_or_else(expired)?;
                let State::Ready(xml) = &session.state else {
                    return Err(invalid("Project import is incomplete"));
                };
                if offset >= xml.len() {
                    return Err(invalid("Invalid Project output offset"));
                }
                session.touched = Instant::now();
                let end = (offset + CHUNK_BYTES).min(xml.len());
                return Ok(json!({ "data": STANDARD.encode(&xml[offset..end]) }));
            }
            "project/close" => {
                let Identity { id } = request(params)?;
                sessions.remove(&id);
            }
            _ => return Err(RpcError::from_code(ErrorCode::MethodNotFound)),
        }
        Ok(Value::Null)
    }
}
