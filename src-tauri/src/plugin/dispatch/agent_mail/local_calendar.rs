//! Fixed native method and bounded, authenticated stream. The local
//! calendar cannot use the CalDAV, legacy adoption or SMTP adapters.
use super::{
    CoreOperationPermit, IMAP_MAILBOX_OWNER, MAX_WAIT, PluginError, PluginRegistry, Reader,
    agenda::local_stream, cancelled, unavailable,
};
use serde_json::json;
use std::{
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use taomni_mail_api::local_calendar::{
    Action, MAX_FRAME, METHOD, Outcome, Reply, Request, supports,
};
use taomni_plugin_services::OperationKind;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

fn payload(
    request: &Request,
    permit: OperationKind,
    now: i64,
) -> Result<Zeroizing<Vec<u8>>, PluginError> {
    let allowed = match request.action {
        Action::Create { .. } | Action::Remove { .. } => permit == OperationKind::WriteData,
        Action::Get { .. } => matches!(permit, OperationKind::ReadData | OperationKind::WriteData),
        Action::List {} | Action::Availability { .. } => permit == OperationKind::ReadData,
    };
    if !allowed || !request.current(now) {
        return Err(unavailable());
    }
    let bytes = Zeroizing::new(serde_json::to_vec(request).map_err(|_| unavailable())?);
    if bytes.len() as u64 > MAX_FRAME {
        return Err(unavailable());
    }
    Ok(bytes)
}

impl Reader {
    pub(crate) fn local_calendar(
        &self,
        registry: &Arc<PluginRegistry>,
        account: &str,
        action: Action,
        expires_at_ms: i64,
        permit: &CoreOperationPermit,
        until: Instant,
        request_id: &str,
        stop: &CancellationToken,
        authorized: impl Fn() -> bool,
    ) -> Result<Outcome, PluginError> {
        if !supports(
            &self.manifest.version,
            matches!(&action, Action::Availability { .. }),
        ) || !self.manifest.commands.contains(METHOD)
            || !authorized()
            || stop.is_cancelled()
        {
            return Err(unavailable());
        }
        self.verify(registry)?;
        let deadline = until.min(Instant::now() + MAX_WAIT);
        let run = |method, payload| {
            self.invoke(
                registry,
                request_id,
                permit,
                stop,
                &authorized,
                deadline,
                method,
                payload,
            )
        };
        let owns = || run(IMAP_MAILBOX_OWNER, json!({"accountId":account}));
        if owns()? != true || !authorized() {
            return Err(unavailable());
        }
        let now: i64 = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| unavailable())?
            .as_millis()
            .try_into()
            .map_err(|_| unavailable())?;
        let left = deadline
            .saturating_duration_since(Instant::now())
            .as_millis() as i64;
        let request = Request {
            account_id: account.into(),
            action,
            expires_at_ms: expires_at_ms.min(now + left),
        };
        let bytes = payload(&request, permit.kind(), now)?;
        let value = local_stream(METHOD, bytes, deadline, stop, run)?;
        if owns()? != true || stop.is_cancelled() || !authorized() || Instant::now() >= deadline {
            return Err(cancelled());
        }
        permit.check_current().map_err(|_| cancelled())?;
        self.verify(registry)?;
        let reply: Reply = serde_json::from_value(value).map_err(|_| unavailable())?;
        if reply.account_id != account
            || matches!(request.action, Action::Availability { .. })
                != matches!(reply.result, Outcome::Availability { .. })
        {
            return Err(unavailable());
        }
        Ok(reply.result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use taomni_mail_api::local_calendar::{Event, MINUTE};
    #[test]
    fn r1396_device_statistics_never_accept_a_write_permit_or_add_unapproved_fields() {
        use taomni_mail_api::local_calendar::availability::{DAY, Window};
        let now = 21000 * DAY;
        let request = Request {
            account_id: "fixture".into(),
            expires_at_ms: now + 12_000,
            action: Action::Availability {
                window: Window {
                    first_day_ms: now,
                    days: 2,
                    from_minute: 0,
                    until_minute: 1440,
                    offset_minutes: 0,
                },
            },
        };
        for kind in [OperationKind::WriteData, OperationKind::ResetStore] {
            assert!(payload(&request, kind, now).is_err());
        }
        assert!(payload(&request, OperationKind::ReadData, now + 12_000).is_err());
        let bytes = payload(&request, OperationKind::ReadData, now).unwrap();
        let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            value,
            json!({"accountId":"fixture","expiresAtMs":now+12_000,"action":{
                "kind":"availability","window":{"firstDayMs":now,"days":2,"offsetMinutes":0,"fromMinute":0,"untilMinute":1440}
            }})
        );
    }
    #[test]
    fn r576_stream_uses_its_own_deadline_and_exact_read_or_write_permit() {
        let now = 1_800_000_000_000;
        let event = Event {
            id: uuid::Uuid::new_v4().to_string(),
            title: "One appointment".into(),
            start_ms: now + 60 * MINUTE,
            end_ms: now + 90 * MINUTE,
            offset_minutes: 480,
        };
        let id = event.id.clone();
        let request = |action| Request {
            account_id: "owner".into(),
            expires_at_ms: now + 12_000,
            action,
        };
        for op in [
            Action::Create {
                event: event.clone(),
            },
            Action::Remove { event },
        ] {
            let send = request(op);
            assert!(payload(&send, OperationKind::ReadData, now).is_err());
            assert!(payload(&send, OperationKind::WriteData, now + 12_000).is_err());
            let bytes = payload(&send, OperationKind::WriteData, now).unwrap();
            let value: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["accountId"], "owner");
            assert_eq!(value["action"]["event"]["id"], id);
            assert_eq!(value["action"]["event"].as_object().unwrap().len(), 5);
            assert_eq!(value.as_object().unwrap().len(), 3);
        }
        let open = request(Action::List {});
        assert!(payload(&open, OperationKind::WriteData, now).is_err());
        assert!(payload(&open, OperationKind::ReadData, now).is_ok());
        for permit in [OperationKind::ReadData, OperationKind::WriteData] {
            assert!(payload(&request(Action::Get { id: id.clone() }), permit, now).is_ok());
        }
        assert!(payload(&open, OperationKind::ResetStore, now).is_err());
    }
}
