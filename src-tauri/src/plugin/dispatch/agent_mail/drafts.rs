//! One local-only draft. No draft list, legacy adoption, MIME upload,
//! attachments, remote location, Outbox, deletion or sender credentials.
use super::{
    CoreOperationPermit, IMAP_MAILBOX_OWNER, MAX_WAIT, PluginError, PluginRegistry, Reader,
    agenda::local_stream, cancelled, unavailable,
};
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};
use taomni_mail_api::LOCAL_DRAFTS;
use taomni_mail_storage::drafts::{DraftAction, DraftRequest, MailDraftSaveRequest};
use taomni_plugin_services::OperationKind;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;
use zeroize::Zeroizing;

pub(crate) enum Draft<'a> {
    Get(Uuid),
    Save {
        id: Uuid,
        to: &'a str,
        subject: &'a str,
        text: &'a str,
    },
}

impl Draft<'_> {
    fn payload(
        self,
        account: &str,
        kind: OperationKind,
    ) -> Result<Zeroizing<Vec<u8>>, PluginError> {
        let action = match self {
            Self::Get(id)
                if matches!(kind, OperationKind::ReadData | OperationKind::WriteData)
                    && id.get_version_num() == 4 =>
            {
                DraftAction::Get { id: id.to_string() }
            }
            Self::Save {
                id,
                to,
                subject,
                text,
            } if kind == OperationKind::WriteData && id.get_version_num() == 4 => {
                DraftAction::Save {
                    draft: MailDraftSaveRequest {
                        id: Some(id.to_string()),
                        to: vec![to.into()],
                        cc: Vec::new(),
                        bcc: Vec::new(),
                        subject: subject.into(),
                        text_body: text.into(),
                        html_body: String::new(),
                        attachments: Vec::new(),
                        reply_context: None,
                        remote_draft_folder: None,
                        remote_draft_uid: None,
                    },
                }
            }
            _ => return Err(unavailable()),
        };
        let request = DraftRequest {
            account_id: account.into(),
            action,
        };
        serde_json::to_vec(&request)
            .map(Zeroizing::new)
            .map_err(|_| unavailable())
    }
}

impl Reader {
    pub(crate) fn local_draft(
        &self,
        registry: &Arc<PluginRegistry>,
        account: &str,
        draft: Draft<'_>,
        permit: &CoreOperationPermit,
        until: Instant,
        request_id: &str,
        stop: &CancellationToken,
        authorized: impl Fn() -> bool,
    ) -> Result<Value, PluginError> {
        if !self.manifest.commands.contains(LOCAL_DRAFTS) || !authorized() {
            return Err(unavailable());
        }
        let deadline = until.min(Instant::now() + MAX_WAIT);
        let run = |method: &'static str, payload: Value| {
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
        let bytes = draft.payload(account, permit.kind())?;
        if owns()? != true || !authorized() {
            return Err(unavailable());
        }
        let result = local_stream(LOCAL_DRAFTS, bytes, deadline, stop, run)?;
        if owns()? != true || stop.is_cancelled() || !authorized() {
            return Err(cancelled());
        }
        permit.check_current().map_err(|_| cancelled())?;
        self.verify(registry)?;
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r306_draft_transfer_excludes_upload_queue_and_adoption_and_needs_write_permit() {
        let id = Uuid::new_v4();
        let save = || Draft::Save {
            id,
            to: "target@example.test",
            subject: "Fixture",
            text: "Body",
        };
        assert!(save().payload("local", OperationKind::ReadData).is_err());
        assert!(
            Draft::Get(Uuid::nil())
                .payload("local", OperationKind::ReadData)
                .is_err()
        );
        assert!(
            Draft::Get(id)
                .payload("local", OperationKind::ResetStore)
                .is_err()
        );
        let saved = save().payload("local", OperationKind::WriteData).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&saved).unwrap(),
            json!({
                "accountId":"local","action":{"operation":"save","draft":{
                    "id":id.to_string(),"to":["target@example.test"],"cc":[],"bcc":[],"subject":"Fixture",
                    "textBody":"Body","htmlBody":"","attachments":[],"replyContext":null,
                    "remoteDraftFolder":null,"remoteDraftUid":null
                }}
            })
        );
        for kind in [OperationKind::ReadData, OperationKind::WriteData] {
            let bytes = Draft::Get(id).payload("local", kind).unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes).unwrap(),
                json!({
                    "accountId":"local","action":{"operation":"get","id":id.to_string()}
                })
            );
        }
    }
}
