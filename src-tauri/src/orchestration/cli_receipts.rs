//! IPC-only completion receipts. Normal execution always requires a live
//! lease. A receipt cannot re-enter dispatch or return any command payload.
use super::*;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const TTL: Duration = Duration::from_secs(24 * 3600);
const LIMIT: usize = 32_768;

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    request_id: String,
    command: String,
    args_hash: String,
    generation: String,
    instance_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Query {
    binding: Binding,
    secret: String,
}

#[derive(PartialEq, Eq)]
struct Owner {
    subject: String,
    run: Option<String>,
    dispatch: Option<String>,
    epoch: Option<u64>,
    vault_epoch: u64,
}

struct Entry {
    binding: Binding,
    owner: Owner,
    start: Instant,
    // No token, error detail, parameters, execution output or entity IDs.
    outcome: Option<(bool, u64)>,
}

#[derive(Default)]
pub(super) struct Receipts(Mutex<HashMap<String, Entry>>);

fn denied() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::Unauthorized,
        false,
        "orch.error.cliReceiptUnavailable",
    )
}

impl Receipts {
    pub(super) fn register(
        &self,
        service: &OrchestrationService,
        principal: &AuthenticatedPrincipal,
        request: &OrchestrationRequest,
        envelope: &Value,
        epoch: u64,
    ) -> Result<String, OrchestrationError> {
        let digest = envelope["receiptVerifier"]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(denied)?;
        let binding: Binding =
            serde_json::from_value(envelope["proof"].clone()).map_err(|_| denied())?;
        let mut params = request.params.clone();
        params.sort_all_objects();
        if binding.request_id != request.request_id
            || binding.command != request.command
            || binding.request_id.len() > 128
            || binding.command.len() > 128
            || binding.generation != service.generation()
            || binding.instance_id != service.instance_id()
            || binding.args_hash != hex::encode(Sha256::digest(params.to_string()))
        {
            return Err(denied());
        }
        let owner = Owner {
            subject: principal.subject.clone(),
            run: principal.run_id.clone(),
            dispatch: principal.dispatch_id.clone(),
            epoch: principal.epoch,
            vault_epoch: epoch,
        };
        let mut entries = self.0.lock().map_err(|_| denied())?;
        if entries.len() >= LIMIT {
            entries.retain(|_, entry| entry.start.elapsed() < TTL);
        }
        if entries.len() >= LIMIT || entries.contains_key(digest) {
            return Err(denied());
        }
        entries.insert(
            digest.to_owned(),
            Entry {
                binding,
                owner,
                start: Instant::now(),
                outcome: None,
            },
        );
        Ok(digest.to_owned())
    }

    pub(super) fn complete(&self, digest: &str, response: &OrchestrationResponse) {
        if let Ok(mut entries) = self.0.lock()
            && let Some(entry) = entries.get_mut(digest)
            && entry.binding.request_id == response.request_id
            && entry.outcome.is_none()
        {
            let seq = response
                .seq
                .as_deref()
                .and_then(|s| s.parse().ok())
                .unwrap_or_default();
            entry.outcome = Some((response.ok, seq));
        }
    }

    pub(super) fn lookup(
        &self,
        service: &OrchestrationService,
        envelope: &Value,
        hs: &HandshakeRequest,
        audience: &str,
    ) -> OrchestrationResponse {
        let fail = || OrchestrationResponse::failure("unknown", denied(), None);
        if audience != "cli"
            || envelope.get("request").is_some()
            || hs.lease_token.is_some()
            || !hs.capabilities.contains(&cli_pairing())
        {
            return fail();
        }
        let Ok(query) = serde_json::from_value::<Query>(envelope["receiptQuery"].clone()) else {
            return fail();
        };
        if query.secret.len() != 64 {
            return fail();
        }
        let digest = hex::encode(Sha256::digest(query.secret.as_bytes()));
        let Ok(entries) = self.0.lock() else {
            return fail();
        };
        let Some(entry) = entries.get(&digest) else {
            return fail();
        };
        if entry.start.elapsed() >= TTL
            || entry.binding != query.binding
            || entry.binding.instance_id != service.instance_id()
            || entry.binding.generation != service.generation()
        {
            return fail();
        }
        let Ok(_gate) = service.authority_guard("cli.receipt", entry.owner.vault_epoch) else {
            return fail();
        };
        let Some((accepted, seq)) = entry.outcome else {
            return OrchestrationResponse::failure(
                query.binding.request_id,
                OrchestrationError::new(ErrorCode::Conflict, true, "orch.error.cliReceiptPending"),
                None,
            );
        };
        OrchestrationResponse::success(
            query.binding.request_id,
            seq,
            json!({"receiptOnly":true,"accepted":accepted}),
            None,
        )
    }
}

#[test]
fn r66_original_cli_receipt_survives_settlement_without_reexecution_or_payload() {
    let service = Arc::new(OrchestrationService::open_in_memory("g").unwrap());
    let registry = ProxyLeaseRegistry::default();
    let lease = registry
        .issue(
            "coord",
            PrincipalRole::Coordinator,
            service.generation(),
            service.instance_id(),
            None,
            None,
            1,
            "cli",
            now_ms(),
        )
        .unwrap();
    let secret = "a".repeat(64);
    let verifier = hex::encode(Sha256::digest(secret.as_bytes()));
    let mut handshake = json!({"generation":"g","instanceId":service.instance_id(),
        "protocol":crate::orchestration::contract::ORCHESTRATION_PROTOCOL_V1,
        "capabilities":["cli",cli_pairing()]});
    let mut params =
        json!({"projectId":"repo","baseRef":"main","objective":"private task","leadAgent":"Codex"});
    params.sort_all_objects();
    let proof = json!({"command":"run.create","requestId":"id","argsHash":hex::encode(Sha256::digest(params.to_string())),
        "generation":"g","instanceId":service.instance_id()});
    let mut send = json!({"handshake":handshake,"proof":proof,"receiptVerifier":verifier,"request":{
        "command":"run.create","requestId":"id","params":params,"protocol":handshake["protocol"]}});
    send["handshake"]["leaseToken"] = json!(lease.token);
    let call = |v: &Value| handle_ipc_envelope(&service, &registry, v, "cli");
    let mut wrong = send.clone();
    wrong["request"]["params"]["objective"] = json!("different");
    assert!(!call(&wrong).ok);
    let first = call(&send);
    assert!(first.ok, "{first:?}");
    assert!(!call(&send).ok);
    registry.revoke_all();
    assert!(!call(&send).ok);
    handshake["leaseToken"] = Value::Null;
    let query = json!({"handshake":handshake,"receiptQuery":{"binding":proof,"secret":secret}});
    for _ in 0..2 {
        let receipt = call(&query);
        assert_eq!(receipt.seq, first.seq);
        assert_eq!(
            receipt.result,
            Some(json!({"accepted":true,"receiptOnly":true}))
        );
    }
    for path in [
        "/receiptQuery/secret",
        "/receiptQuery/binding/requestId",
        "/receiptQuery/binding/command",
        "/receiptQuery/binding/argsHash",
        "/receiptQuery/binding/instanceId",
        "/handshake/generation",
    ] {
        let mut changed = query.clone();
        *changed.pointer_mut(path).unwrap() = json!("invalid");
        assert!(!call(&changed).ok);
    }
    let mut mixed = query.clone();
    mixed["request"] = send["request"].clone();
    assert!(!call(&mixed).ok);
    registry
        .receipts
        .0
        .lock()
        .unwrap()
        .get_mut(&verifier)
        .unwrap()
        .start -= TTL;
    assert!(!call(&query).ok);
}
