//! Optional one-time challenge release. The issuer must already know the
//! complete next page. No query enumerates accounts, heads or open windows.
use super::*;
use crate::orchestration::contract::{HandshakeRequest, OrchestrationResponse};
use trust::Identity;

pub(in crate::orchestration) const PICKUP: &str = "taomni.billing.pickup.v1";
const FRESH_MS: i64 = 30_000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Claim {
    identity: Identity,
    profile_generation: String,
    request_id: String,
    sequence: u64,
    previous_sha256: String,
    page_sha256: String,
    issued_at_ms: i64,
}

impl trust::Signed for Claim {
    const DOMAIN: &'static [u8] = b"taomni.billing.pickup.v1\0";

    fn identity(&self) -> &Identity {
        &self.identity
    }
}

fn bound(store: &OrchestrationStore, source: &Source, id: &Identity) -> Result<()> {
    if !source.matches(id) || !id.can_request_delivery()? {
        return Err(invalid());
    }
    // Equal account aliases do not prove that the original login,
    // credential generation and native session still match.
    let encoded = serde_json::to_string(id).map_err(|_| invalid())?;
    let known: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(
            SELECT 1 FROM billing_identities b
            JOIN sessions a ON a.dispatch_id=b.dispatch_id
                AND a.native_session_ref=b.native_session_ref AND a.provider=?1
            WHERE b.profile_generation=?2 AND b.identity_json=?3
        )",
            params![id.provider, source.generation, encoded],
            |r| r.get(0),
        )
        .map_err(|_| invalid())?;
    if known { Ok(()) } else { Err(stale()) }
}

pub(super) fn eligible(store: &OrchestrationStore, source: &Source) -> Result<bool> {
    let mut query = store.conn.prepare(
        "SELECT DISTINCT b.identity_json FROM billing_identities b
         JOIN sessions a ON a.dispatch_id=b.dispatch_id AND a.native_session_ref=b.native_session_ref
         WHERE a.provider=?1 AND b.profile_generation=?2
           AND length(CAST(b.identity_json AS BLOB))<=4096 LIMIT 4097"
    ).map_err(|_| invalid())?;
    let rows = query
        .query_map(params![source.provider, source.generation], |r| {
            r.get::<_, String>(0)
        })
        .map_err(|_| invalid())?;
    let mut found = false;
    for (index, row) in rows.enumerate() {
        if index >= 4096 {
            return Err(invalid());
        }
        let raw = row.map_err(|_| invalid())?;
        let id: Identity = serde_json::from_str(&raw).map_err(|_| invalid())?;
        if source.matches(&id)
            && id.can_request_delivery().unwrap_or(false)
            && serde_json::to_string(&id).map_err(|_| invalid())? == raw
        {
            found = true;
        }
    }
    Ok(found)
}

pub(super) enum Handoff {
    Manual,
    Waiting,
    Issued { identity: Identity, digest: String },
}

impl Handoff {
    pub(super) fn project(&self, result: &mut Value) {
        match self {
            Self::Manual => {}
            Self::Waiting => result["pickup"] = json!({"status":"waiting"}),
            Self::Issued { digest, .. } => {
                result["pickup"] = json!({"status":"issued","pageSha256":digest});
            }
        }
    }

    pub(super) fn check(&self, store: &OrchestrationStore, source: &Source) -> Result<()> {
        match self {
            Self::Manual => Ok(()),
            Self::Waiting => {
                if eligible(store, source)? {
                    Ok(())
                } else {
                    Err(stale())
                }
            }
            Self::Issued { identity, .. } => bound(store, source, identity),
        }
    }

    pub(super) fn permits(&self, id: &Identity, sha256: &str) -> bool {
        match self {
            Self::Manual => true,
            Self::Waiting => false,
            Self::Issued { identity, digest } => identity == id && digest == sha256,
        }
    }
}

impl Claim {
    fn validate(&self, window: &Window, now: i64) -> Result<()> {
        let source = &window.source;
        if self.profile_generation != source.generation
            || self.request_id == window.challenge
            || source.sequence.checked_add(1) != Some(self.sequence)
            || self.previous_sha256 != source.head
            || !(window.issued..=now).contains(&self.issued_at_ms)
            || now.abs_diff(self.issued_at_ms) > FRESH_MS as u64
            || !Uuid::parse_str(&self.request_id).is_ok_and(|u| {
                u.to_string() == self.request_id
                    && u.get_version_num() == 4
                    && u.get_variant() == uuid::Variant::RFC4122
            })
            || self.page_sha256.len() != 64
            || self.page_sha256 == page::START
            || !self
                .page_sha256
                .bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        {
            return Err(invalid());
        }
        Ok(())
    }
}

pub(super) fn release(
    owner: &OrchestrationService,
    epoch: u64,
    handshake: &HandshakeRequest,
    body: &Value,
) -> Result<OrchestrationResponse> {
    if body.as_object().is_none_or(|o| o.len() != 1) {
        return Err(invalid());
    }
    let proof = handshake.lease_token.as_deref().ok_or_else(invalid)?;
    let claim: Claim = trust::authenticate(proof)?;
    if body["requestId"] != claim.request_id {
        return Err(invalid());
    }
    // Write only a domain-separated request digest. No account, original
    // request ID, challenge or page data is retained by this operation.
    let operation = page::digest(
        &json!([
            "taomni.billing.pickup.spent.v1",
            claim.profile_generation,
            claim.identity.provider,
            claim.identity.issuer,
            claim.request_id
        ])
        .to_string(),
    );
    owner.commit_then(
        |store| {
            let access = owner.authority_guard(COMMAND, epoch)?;
            let slot = owner.billing_receiver.0.lock().map_err(|_| stale())?;
            let window = slot
                .as_ref()
                .filter(|w| matches!(w.handoff, Handoff::Waiting) && w.input.is_none())
                .ok_or_else(invalid)?;
            window.verify(store, epoch, &window.challenge)?;
            bound(store, &window.source, &claim.identity)?;
            let now = now_ms();
            window.check_clock(epoch, now)?;
            claim.validate(window, now)?;
            let changed = store
                .conn
                .execute(
                    "INSERT INTO audit_log(operation_id,actor,policy,decision,result,created_at)
             SELECT ?1,'issuer','billing.pickup.v1','authorized','consumed',?2
             WHERE NOT EXISTS (SELECT 1 FROM audit_log
                 WHERE policy='billing.pickup.v1' AND operation_id=?1)",
                    params![operation, now],
                )
                .map_err(|_| invalid())?;
            if changed != 1 {
                return Err(stale());
            }
            let verified: i64 = store
                .conn
                .query_row(
                    "SELECT count(*) FROM audit_log WHERE operation_id=?1 AND actor='issuer'
               AND policy='billing.pickup.v1' AND decision='authorized'
               AND result='consumed' AND created_at=?2",
                    params![operation, now],
                    |row| row.get(0),
                )
                .map_err(|_| invalid())?;
            if verified != 1 {
                return Err(invalid());
            }
            Ok((access, slot))
        },
        |(_access, mut slot)| {
            // Publication occurs only after COMMIT. Lost replies consume the
            // authorization without disclosing another challenge on replay.
            let window = slot.as_mut().ok_or_else(stale)?;
            window.check_clock(epoch, now_ms())?;
            claim.validate(window, now_ms())?;
            let response = json!({
                "status":"issued","challenge":window.challenge,
                "issuedAtMs":window.issued,"expiresAtMs":window.issued + WINDOW_MS,
                "proofSha256":page::digest(proof)
            });
            window.handoff = Handoff::Issued {
                identity: claim.identity.clone(),
                digest: claim.page_sha256.clone(),
            };
            Ok(OrchestrationResponse::success(
                claim.request_id.clone(),
                0,
                response,
                None,
            ))
        },
    )
}
