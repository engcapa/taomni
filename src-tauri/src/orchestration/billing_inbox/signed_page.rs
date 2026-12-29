//! Restricted local IPC frame. No execution command, proxy role, invoice
//! approval or account query is reachable with this signed deposit lease.
use super::*;
use crate::orchestration::{
    contract::{HandshakeRequest, OrchestrationResponse},
    ipc::cli_pairing,
};

pub(in crate::orchestration) const AUDIENCE: &str = "taomni.billing.delivery.v1";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proof {
    identity: trust::Identity,
    profile_generation: String,
    challenge: String,
    page_sha256: String,
    issued_at_ms: i64,
}

impl trust::Signed for Proof {
    const DOMAIN: &'static [u8] = b"taomni.billing.delivery.v1\0";

    fn identity(&self) -> &trust::Identity {
        &self.identity
    }
}

impl Input {
    pub(super) fn verify(&self, window: &Window, now: i64) -> Result<Page> {
        let proof: Proof = trust::authenticate(&self.proof)?;
        if proof.challenge != window.challenge
            || proof.profile_generation != window.source.generation
            || !(window.issued..=now).contains(&proof.issued_at_ms)
            || !window.source.matches(&proof.identity)
            || !window.handoff.permits(&proof.identity, &proof.page_sha256)
            || page::digest(&self.page) != proof.page_sha256
        {
            return Err(invalid());
        }
        let page = Page::decode(self.page.as_bytes(), &window.source, now)?;
        if page.header.identity != proof.identity || page.header.issued_at_ms > proof.issued_at_ms {
            return Err(invalid());
        }
        Ok(page)
    }
}

fn receive(
    owner: &OrchestrationService,
    envelope: &Value,
    audience: &str,
) -> Result<OrchestrationResponse> {
    if audience != "cli"
        || !owner.is_primary_writer()
        || owner.is_read_only()
        || envelope.as_object().is_none_or(|o| o.len() != 2)
    {
        return Err(invalid());
    }
    let epoch = owner.capture_request_epoch(COMMAND)?;
    let mut hs: HandshakeRequest =
        serde_json::from_value(envelope["handshake"].clone()).map_err(|_| invalid())?;
    owner.handshake(&hs)?;
    if hs.capabilities == [cli_pairing(), PICKUP.to_string()] {
        return pickup::release(owner, epoch, &hs, &envelope["statementPickup"]);
    }
    if hs.capabilities != [cli_pairing(), AUDIENCE.to_string()] {
        return Err(invalid());
    }
    let body = &envelope["statementDelivery"];
    if body.as_object().is_none_or(|o| o.len() != 3) {
        return Err(invalid());
    }
    let challenge = body["challenge"].as_str().ok_or_else(invalid)?;
    let request = body["requestId"].as_str().ok_or_else(invalid)?;
    let page = body["page"].as_str().ok_or_else(invalid)?;
    let proof = hs.lease_token.take().ok_or_else(invalid)?;
    if page.len() > page::MAX_BYTES
        || proof.len() > trust::MAX_ENVELOPE
        || !Uuid::parse_str(request)
            .is_ok_and(|u| u.to_string() == request && u.get_version_num() == 4)
    {
        return Err(invalid());
    }
    let store = owner.store_guard()?;
    let _guard = owner.authority_guard(COMMAND, epoch)?;
    let mut slot = owner.billing_receiver.0.lock().map_err(|_| stale())?;
    let window = slot
        .as_mut()
        .filter(|w| w.input.is_none() && w.challenge == challenge)
        .ok_or_else(stale)?;
    window.verify(&store, epoch, challenge)?;
    let input = Input {
        proof: Zeroizing::new(proof),
        page: Zeroizing::new(page.to_owned()),
    };
    // No trial accounting and no writer transaction on this path. Only the
    // desktop can compute or observe a projection, then confirm the page.
    input.verify(window, now_ms())?;
    window.check_clock(epoch, now_ms())?;
    window.input = Some(input);
    Ok(OrchestrationResponse::success(
        request,
        0,
        json!({"status":"received","pageSha256":page::digest(page)}),
        None,
    ))
}

pub(in crate::orchestration) fn deposit(
    owner: &OrchestrationService,
    envelope: &Value,
    audience: &str,
) -> OrchestrationResponse {
    // Only the isolated, explicitly configured hosted test has a synthetic
    // trust root on a different listener thread. Never install a global pin.
    #[cfg(test)]
    let old = owner
        .billing_receiver
        .1
        .get()
        .map(|pins| trust::TEST_ISSUERS.with(|v| v.replace(Some(pins.clone()))));
    let result = receive(owner, envelope, audience);
    #[cfg(test)]
    if let Some(old) = old {
        trust::TEST_ISSUERS.with(|v| v.replace(old));
    }
    result.unwrap_or_else(|_| {
        OrchestrationResponse::failure(
            "denied",
            OrchestrationError::new(
                ErrorCode::Unauthorized,
                false,
                "orch.error.billingDeliveryDenied",
            ),
            None,
        )
    })
}
