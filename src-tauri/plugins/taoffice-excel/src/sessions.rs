use crate::legacy_workbook::{LegacyFormat, LegacyWorkbook};
use crate::workbook_package::{MAX_INPUT_BYTES, invalid};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, hash_map::Entry},
    io,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};
use taomni_plugin_api::{ErrorCode, RpcError};
use taomni_plugin_sdk::{Operation, PluginHandler};
use uuid::Uuid;

const MAX_OPEN: usize = 6;
const CHUNK_BYTES: usize = 768 * 1024;
const TRANSFER_IDLE: Duration = Duration::from_secs(30);
const CONVERTED_IDLE: Duration = Duration::from_secs(20 * 60);

pub struct Workbooks {
    sessions: Arc<Mutex<HashMap<Uuid, Session>>>,
}

struct Session {
    touched: Instant,
    state: State,
    converted: Option<ConvertedResult>,
}

struct ConvertedResult {
    id: Uuid,
    bytes: Arc<[u8]>,
}

enum State {
    Upload {
        expected: usize,
        bytes: Vec<u8>,
        format: Option<LegacyFormat>,
    },
    Converted,
}

#[derive(Deserialize)]
struct Identity {
    id: Uuid,
}

#[derive(Deserialize)]
struct Begin {
    id: Uuid,
    size: usize,
    format: Option<LegacyFormat>,
}

#[derive(Deserialize)]
struct Append {
    id: Uuid,
    offset: usize,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConvertRequest {
    id: Uuid,
    copy_id: Uuid,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyChunk {
    id: Uuid,
    copy_id: Uuid,
    offset: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CopyIdentity {
    id: Uuid,
    copy_id: Uuid,
}

fn request<T: DeserializeOwned>(params: Option<Value>) -> Result<T, RpcError> {
    serde_json::from_value(params.unwrap_or(Value::Null)).map_err(invalid)
}

fn expired() -> RpcError {
    invalid("This workbook session expired. Reopen the workbook to continue.")
}

fn active(sessions: &mut HashMap<Uuid, Session>, id: Uuid) -> Result<&mut Session, RpcError> {
    let session = sessions.get_mut(&id).ok_or_else(expired)?;
    session.touched = Instant::now();
    Ok(session)
}

fn append(state: &mut State, request: Append) -> Result<(), RpcError> {
    let State::Upload {
        expected, bytes, ..
    } = state
    else {
        return Err(invalid("Workbook is already converted"));
    };
    if request.offset != bytes.len() || request.data.len() > CHUNK_BYTES.div_ceil(3) * 4 {
        return Err(invalid("Workbook transfer is out of sequence"));
    }
    let chunk = STANDARD.decode(request.data).map_err(invalid)?;
    if chunk.is_empty() || chunk.len() > CHUNK_BYTES || chunk.len() > *expected - bytes.len() {
        return Err(invalid("Invalid workbook transfer block"));
    }
    bytes.extend(chunk);
    Ok(())
}

impl Workbooks {
    pub fn new() -> io::Result<Self> {
        let sessions = Arc::new(Mutex::new(HashMap::<Uuid, Session>::new()));
        let active = Arc::downgrade(&sessions);
        thread::Builder::new()
            .name("excel-convert-expiry".into())
            .spawn(move || {
                loop {
                    thread::sleep(Duration::from_secs(10));
                    let Some(sessions) = active.upgrade() else {
                        break;
                    };
                    let Ok(mut sessions) = sessions.lock() else {
                        break;
                    };
                    sessions.retain(|_, session| {
                        let idle = match &session.state {
                            State::Converted => CONVERTED_IDLE,
                            State::Upload { .. } => TRANSFER_IDLE,
                        };
                        session.touched.elapsed() < idle
                    });
                }
            })?;
        Ok(Self { sessions })
    }
}

impl PluginHandler for Workbooks {
    fn invoke(
        &self,
        operation: &Operation,
        method: &str,
        params: Option<Value>,
    ) -> Result<Value, RpcError> {
        operation.check_current()?;
        let mut sessions = self
            .sessions
            .lock()
            .map_err(|_| RpcError::from_code(ErrorCode::InternalError))?;
        match method {
            "workbook/begin" => {
                let Begin { id, size, format } = request(params)?;
                if size == 0 || size > MAX_INPUT_BYTES {
                    return Err(invalid(
                        "Workbook conversion requires a file between 1 byte and 512 MiB",
                    ));
                }
                if sessions.len() >= MAX_OPEN {
                    return Err(invalid(
                        "Close another Excel workbook before opening this one",
                    ));
                }
                let Entry::Vacant(slot) = sessions.entry(id) else {
                    return Err(invalid("Workbook session already exists"));
                };
                slot.insert(Session {
                    touched: Instant::now(),
                    state: State::Upload {
                        expected: size,
                        bytes: Vec::new(),
                        format,
                    },
                    converted: None,
                });
            }
            "workbook/append" => {
                let upload: Append = request(params)?;
                append(&mut active(&mut sessions, upload.id)?.state, upload)?;
            }
            "workbook/convert" => {
                let ConvertRequest { id, copy_id } = request(params)?;
                let session = active(&mut sessions, id)?;
                session.converted = None;
                let State::Upload {
                    expected,
                    bytes,
                    format,
                } = &mut session.state
                else {
                    return Err(invalid("Workbook transfer is incomplete"));
                };
                if bytes.len() != *expected {
                    return Err(invalid("An incomplete workbook was received"));
                }
                let Some(format) = *format else {
                    return Err(invalid("Workbook transfer is incomplete"));
                };
                let bytes = std::mem::take(bytes);
                let mut workbook =
                    LegacyWorkbook::open(bytes, format, || operation.check_current())?;
                let converted = workbook.convert_xlsx(|| operation.check_current())?;
                operation.check_current()?;
                let size = converted.len();
                session.state = State::Converted;
                session.converted = Some(ConvertedResult {
                    id: copy_id,
                    bytes: Arc::from(converted.as_slice()),
                });
                return Ok(json!({ "size": size }));
            }
            "workbook/copyChunk" => {
                let CopyChunk {
                    id,
                    copy_id,
                    offset,
                } = request(params)?;
                let converted = active(&mut sessions, id)?
                    .converted
                    .as_ref()
                    .filter(|converted| converted.id == copy_id && offset < converted.bytes.len())
                    .ok_or_else(|| invalid("The converted workbook is unavailable"))?;
                let end = converted.bytes.len().min(offset + CHUNK_BYTES);
                return Ok(json!({ "data": STANDARD.encode(&converted.bytes[offset..end]) }));
            }
            "workbook/releaseCopy" => {
                let CopyIdentity { id, copy_id } = request(params)?;
                if let Some(session) = sessions.get_mut(&id)
                    && session
                        .converted
                        .as_ref()
                        .is_some_and(|converted| converted.id == copy_id)
                {
                    session.converted = None;
                }
            }
            "workbook/close" => {
                let Identity { id } = request(params)?;
                sessions.remove(&id);
            }
            _ => return Err(RpcError::from_code(ErrorCode::MethodNotFound)),
        }
        Ok(Value::Null)
    }
}
