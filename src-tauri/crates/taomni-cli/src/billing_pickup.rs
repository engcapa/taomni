//! A signed challenge request is a distinct one-use lease. It cannot
//! enumerate sources, read ledger progress or act as a dispatch lease.
use super::*;
use std::io::IsTerminal;
use uuid::Uuid;

const AUDIENCE: &str = "taomni.billing.pickup.v1";
const MAX: usize = 16 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Proof {
    payload: String,
    signature_hex: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Bound {
    profile_generation: String,
    request_id: String,
    identity: Value,
    page_sha256: String,
    previous_sha256: String,
    sequence: u64,
    issued_at_ms: i64,
}

fn valid_uuid(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|u| {
        u.to_string() == s && u.get_version_num() == 4 && u.get_variant() == uuid::Variant::RFC4122
    })
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn profile(args: &[String]) -> Option<&str> {
    let [arg, path, lease, mode] = args else {
        return None;
    };
    (arg == "--profile-dir"
        && Path::new(path).is_absolute()
        && lease == "--pickup-stdin"
        && mode == "--json")
        .then_some(path)
}

struct Request {
    binding: Bound,
    digest: String,
    frame: Value,
}

impl Request {
    fn read(reader: impl Read, discovery: &DiscoveryFile) -> Option<Self> {
        let mut text = String::new();
        reader.take(MAX as u64 + 3).read_to_string(&mut text).ok()?;
        let line = text.strip_suffix('\n')?;
        let raw = line.strip_suffix('\r').unwrap_or(line);
        if raw.len() > MAX || raw.contains(['\n', '\r']) {
            return None;
        }
        let proof: Proof = serde_json::from_str(raw).ok()?;
        let binding: Bound = serde_json::from_str(&proof.payload).ok()?;
        if proof.signature_hex.len() != 128
            || !proof.signature_hex.bytes().all(|b| b.is_ascii_hexdigit())
            || !valid_uuid(&binding.request_id)
            || discovery.generation != binding.profile_generation
            || !binding.identity.is_object()
            || binding.issued_at_ms < 1
            || !digest(&binding.page_sha256)
            || binding.page_sha256 == "0".repeat(64)
            || !digest(&binding.previous_sha256)
            || (binding.sequence == 1) != (binding.previous_sha256 == "0".repeat(64))
            || !(1..=9_007_199_254_740_991).contains(&binding.sequence)
        {
            return None;
        }
        let frame = json!({
            "handshake": {"protocol":PROTOCOL_V1,"capabilities":[cli_pairing(),AUDIENCE],
                "generation":discovery.generation,"instanceId":discovery.instance_id,"leaseToken":raw},
            "statementPickup": {"requestId":binding.request_id},
        });
        Some(Self {
            binding,
            digest: sha256_hex(raw),
            frame,
        })
    }

    fn receipt(&self, reply: &Value) -> Option<Value> {
        let data = &reply["result"];
        let challenge = data["challenge"].as_str()?;
        let issued = data["issuedAtMs"].as_i64()?;
        let expires = data["expiresAtMs"].as_i64()?;
        let claimed = self.binding.issued_at_ms;
        if !valid_uuid(challenge)
            || challenge == self.binding.request_id
            || issued < 1
            || claimed < issued
            || claimed >= expires
            || issued.checked_add(300000) != Some(expires)
            || *reply
                != json!({"ok":true,"requestId":self.binding.request_id,"seq":"0","result":{
                    "status":"issued","challenge":challenge,"issuedAtMs":issued,"expiresAtMs":expires,
                    "proofSha256":self.digest,
                }})
        {
            return None;
        }
        Some(
            json!({"ok":true,"status":"issued","requestId":self.binding.request_id,
            "challenge":challenge,"expiresAtMs":expires}),
        )
    }
}

fn fail(code: u8, key: &str) -> ExitCode {
    emit_json_and_exit(&json!({"ok":false,"error":{"messageKey":key}}), code)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let Some(path) = profile(args) else {
        return fail(2, "cli.billingPickupInput");
    };
    let Ok(discovery) = find_discovery(Some(path)) else {
        return fail(5, "cli.billingDeliveryUnavailable");
    };
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return fail(2, "cli.billingPickupInput");
    }
    let Some(input) = Request::read(stdin.lock(), &discovery) else {
        return fail(2, "cli.billingPickupInput");
    };
    let Ok(result) = send_framed_request(&discovery.endpoint, &input.frame) else {
        return fail(6, "cli.billingDeliveryCheckDesktop");
    };
    if let Some(receipt) = input.receipt(&result) {
        emit_json_and_exit(&receipt, 0)
    } else if result["ok"] == false
        && result["requestId"] == "denied"
        && result["error"]["messageKey"] == "orch.error.billingDeliveryDenied"
    {
        fail(3, "cli.billingDeliveryDenied")
    } else {
        fail(6, "cli.billingDeliveryCheckDesktop")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wire() -> (DiscoveryFile, String) {
        let discovery = DiscoveryFile {
            cli_pairing: cli_pairing(),
            protocol: PROTOCOL_V1.into(),
            generation: "g".into(),
            instance_id: "i".into(),
            endpoint: "unused".into(),
            transport: "unused".into(),
        };
        let body = json!({"identity":{},"sequence":1,"previousSha256":"0".repeat(64),
            "pageSha256":"a".repeat(64),"profileGeneration":"g","issuedAtMs":120,
            "requestId":Uuid::new_v4().to_string()});
        let line = json!({"payload":body.to_string(),"signatureHex":"aa".repeat(64)});
        (discovery, format!("{line}\r\n"))
    }

    #[test]
    fn r531_pickup_never_accepts_a_deposit_worker_lease_or_second_line() {
        let path = if cfg!(windows) { r"C:\qa" } else { "/qa" };
        let mut args = ["--profile-dir", path, "--pickup-stdin", "--json"].map(str::to_string);
        assert_eq!(profile(&args), Some(path));
        for other in [
            "--delivery-stdin",
            "--lease-stdin",
            "--lease-token",
            "--body",
            "--full",
        ] {
            args[2] = other.to_string();
            assert!(profile(&args).is_none());
        }
        let (mut discovery, wire) = wire();
        let input = Request::read(wire.as_bytes(), &discovery).unwrap();
        assert!(input.frame.get("statementDelivery").is_none());
        assert!(input.frame.get("request").is_none());
        for invalid in [
            wire.trim().into(),
            wire.clone() + "\n",
            wire.clone() + &wire,
            wire.replace(&"a".repeat(64), &"A".repeat(64)),
            wire.replace("120,", "-10,"),
            format!("{}\n", "x".repeat(MAX + 1)),
        ] {
            assert!(Request::read(invalid.as_bytes(), &discovery).is_none());
        }
        discovery.generation = "b".into();
        assert!(Request::read(wire.as_bytes(), &discovery).is_none());
    }

    #[test]
    fn r531_only_a_matching_fresh_challenge_receipt_can_be_returned_to_the_issuer() {
        let (discovery, wire) = wire();
        let request = Request::read(wire.as_bytes(), &discovery).unwrap();
        let challenge = Uuid::new_v4().to_string();
        let valid = json!({"ok":true,"requestId":request.binding.request_id,"seq":"0","result":{
            "status":"issued","challenge":challenge,"issuedAtMs":100,"expiresAtMs":300100,
            "proofSha256":request.digest}});
        let value = request.receipt(&valid).unwrap();
        assert_eq!(
            value,
            json!({"ok":true,"status":"issued","requestId":request.binding.request_id,
            "challenge":challenge,"expiresAtMs":300100})
        );
        for (key, wrong) in [
            ("/result/status", json!("received")),
            ("/result/challenge", json!(request.binding.request_id)),
            ("/result/proofSha256", json!("a".repeat(64))),
            ("/result/issuedAtMs", json!(121)),
            ("/result/expiresAtMs", json!(300101)),
            ("/requestId", json!(challenge)),
            ("/seq", json!(0)),
        ] {
            let mut changed = valid.clone();
            *changed.pointer_mut(key).unwrap() = wrong;
            assert!(request.receipt(&changed).is_none());
        }
        let mut changed = valid;
        changed["result"]["identity"] = json!({});
        assert!(request.receipt(&changed).is_none());
    }
}
