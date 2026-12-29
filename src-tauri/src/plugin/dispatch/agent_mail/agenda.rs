//! The Mail module's existing calendar stream negotiates optional legacy
//! adoption. A personal read only accepts an already owned cache. It cannot
//! supply an import payload, credentials or a remote calendar request.
use super::{PluginError, Value, unavailable};
use std::time::Instant;
use taomni_mail_api::{
    MailboxRequest,
    imap_exchange::{read_bounded_body_frame, write_body_frame},
};
use taomni_mail_storage::agenda::AgendaAction;
use taomni_plugin_stream::routed_tcp::Route;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite},
    runtime::Handle,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const REPLY_LIMIT: u64 = 256 * 1024;

#[derive(Clone, Copy)]
pub(crate) enum Request {
    State,
    Upcoming(u8),
}
impl Request {
    fn payload(self, account: &str) -> Result<Zeroizing<Vec<u8>>, PluginError> {
        let action = match self {
            Self::State => AgendaAction::ReadState,
            Self::Upcoming(days @ (1 | 3 | 7)) => AgendaAction::List {
                days: i64::from(days),
            },
            _ => return Err(unavailable()),
        };
        let request = MailboxRequest {
            account_id: account.into(),
            action,
        };
        serde_json::to_vec(&request)
            .map(Zeroizing::new)
            .map_err(|_| unavailable())
    }
}

async fn exchange(
    mut stream: impl AsyncRead + AsyncWrite + Unpin,
    bytes: Zeroizing<Vec<u8>>,
) -> Result<Value, PluginError> {
    write_body_frame(&mut stream, &bytes)
        .await
        .map_err(|_| unavailable())?;
    // Byte 1 asks Core to *write* an initial import or mark the account as
    // adopted. Even an empty import is forbidden in a read-only context.
    if stream.read_u8().await.map_err(|_| unavailable())? != 0 {
        return Err(unavailable());
    }
    let reply = Zeroizing::new(
        read_bounded_body_frame(&mut stream, REPLY_LIMIT)
            .await
            .map_err(|_| unavailable())?,
    );
    serde_json::from_slice(&reply).map_err(|_| unavailable())
}

// Called by the IPC blocking task. The stream runs concurrently so a
// bounded reply larger than the duplex buffer cannot deadlock the RPC.
pub(super) fn run(
    request: Request,
    account: &str,
    deadline: Instant,
    stop: &CancellationToken,
    invoke: impl FnOnce(&'static str, Value) -> Result<Value, PluginError>,
) -> Result<Value, PluginError> {
    local_stream(
        taomni_mail_api::CALDAV_AGENDA,
        request.payload(account)?,
        deadline,
        stop,
        invoke,
    )
}

// All typed adapters require the host to have completed adoption before
// access. This transfer never supplies an import, including an empty one.
pub(super) fn local_stream(
    method: &'static str,
    bytes: Zeroizing<Vec<u8>>,
    deadline: Instant,
    stop: &CancellationToken,
    invoke: impl FnOnce(&'static str, Value) -> Result<Value, PluginError>,
) -> Result<Value, PluginError> {
    if !matches!(
        method,
        taomni_mail_api::CALDAV_AGENDA
            | taomni_mail_api::LOCAL_DRAFTS
            | taomni_mail_api::local_calendar::METHOD
    ) {
        return Err(unavailable());
    }
    let runtime = Handle::try_current().map_err(|_| unavailable())?;
    let until = tokio::time::Instant::from_std(deadline);
    let (_route,endpoint,peer)=runtime.block_on(async{
        tokio::select!{
            biased;
            _=stop.cancelled()=>Err(unavailable()),
            result=tokio::time::timeout_at(until,Route::pair())=>result.map_err(|_|unavailable())?.map_err(|_|unavailable()),
        }
    })?;
    let endpoint = serde_json::to_value(endpoint).map_err(|_| unavailable())?;
    let cancel = stop.child_token();
    let pending = cancel.clone();
    let transfer=runtime.spawn(async move{
        tokio::select!{
            biased;
            _=pending.cancelled()=>Err(unavailable()),
            result=tokio::time::timeout_at(until,exchange(peer,bytes))=>result.map_err(|_|unavailable())?,
        }
    });
    let receipt = invoke(method, endpoint);
    let completed = receipt
        .as_ref()
        .is_ok_and(|v| *v == serde_json::json!({"Ok":null}));
    if !completed {
        cancel.cancel();
    }
    let result = runtime.block_on(transfer).map_err(|_| unavailable())??;
    if !completed || stop.is_cancelled() || Instant::now() >= deadline {
        return Err(unavailable());
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    #[tokio::test]
    async fn r291_cached_agenda_never_supplies_an_import_or_writing_command() {
        for marker in [0, 1, 2] {
            let (caller, mut peer) = tokio::io::duplex(4096);
            let bytes = Request::Upcoming(3).payload("fixture").unwrap();
            let (answer, ()) = tokio::join!(exchange(caller, bytes), async {
                let request = read_bounded_body_frame(&mut peer, 1024).await.unwrap();
                assert_eq!(
                    serde_json::from_slice::<Value>(&request).unwrap(),
                    serde_json::json!({"accountId":"fixture","action":{"type":"list","days":3}})
                );
                peer.write_u8(marker).await.unwrap();
                if marker == 0 {
                    write_body_frame(&mut peer, b"[]").await.unwrap();
                }
                let mut rest = Vec::new();
                peer.read_to_end(&mut rest).await.unwrap();
                assert!(rest.is_empty());
            });
            assert_eq!(answer.is_ok(), marker == 0);
        }
        assert!(Request::Upcoming(2).payload("fixture").is_err());
        assert_eq!(
            serde_json::from_slice::<Value>(&Request::State.payload("fixture").unwrap()).unwrap(),
            serde_json::json!({"accountId":"fixture","action":{"type":"readState"}})
        );
    }

    #[tokio::test]
    async fn r291_calendar_stream_rejects_oversized_and_invalid_local_frames() {
        for reply in [None, Some(b"invalid".as_slice())] {
            let (caller, mut peer) = tokio::io::duplex(1024);
            let bytes = Request::State.payload("fixture").unwrap();
            let (answer, ()) = tokio::join!(exchange(caller, bytes), async {
                read_bounded_body_frame(&mut peer, 1024).await.unwrap();
                peer.write_u8(0).await.unwrap();
                if let Some(data) = reply {
                    write_body_frame(&mut peer, data).await.unwrap();
                } else {
                    peer.write_u64(REPLY_LIMIT + 1).await.unwrap();
                }
            });
            assert!(answer.is_err());
        }
    }
}
