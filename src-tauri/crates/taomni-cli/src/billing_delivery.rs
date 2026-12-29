//! An issuer signs the one-shot delivery lease and the exact page separately.
//! This path never registers a command proof or reads a proxy lease.
use super::*;
use std::io::IsTerminal;
use uuid::Uuid;

const AUDIENCE: &str = "taomni.billing.delivery.v1";
const ENVELOPE: usize = 16 * 1024;
const PAGE: usize = 128 * 1024 + ENVELOPE + 2 * 17;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Envelope {
    payload: String,
    signature_hex: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Binding {
    challenge: String,
    page_sha256: String,
    profile_generation: String,
    identity: Value,
    issued_at_ms: i64,
}

fn profile(args: &[String]) -> Option<&str> {
    let [arg, path, lease, mode] = args else {
        return None;
    };
    (arg == "--profile-dir"
        && Path::new(path).is_absolute()
        && lease == "--delivery-stdin"
        && mode == "--json")
        .then_some(path)
}

struct Deposit {
    id: String,
    digest: String,
    frame: Value,
}

impl Deposit {
    fn read(reader: impl Read, discovery: &DiscoveryFile) -> Option<Self> {
        let mut raw = String::new();
        let max = PAGE + ENVELOPE + 2;
        reader.take(max as u64 + 1).read_to_string(&mut raw).ok()?;
        let (proof, page) = raw.split_once('\n')?;
        let proof = proof.strip_suffix('\r').unwrap_or(proof);
        if raw.len() > max
            || proof.len() > ENVELOPE
            || proof.contains('\r')
            || page.len() > PAGE
            || !page.ends_with('\n')
            || !(2..=17).contains(&page.lines().count())
            || page
                .lines()
                .any(|v| v.is_empty() || v.len() > ENVELOPE || v.contains('\r'))
        {
            return None;
        }
        let envelope: Envelope = serde_json::from_str(proof).ok()?;
        let binding: Binding = serde_json::from_str(&envelope.payload).ok()?;
        let challenge = Uuid::parse_str(&binding.challenge).ok()?;
        let digest = sha256_hex(page);
        // Preflight only. Core independently authenticates every signature.
        if challenge.get_version_num() != 4
            || challenge.to_string() != binding.challenge
            || digest != binding.page_sha256
            || binding.profile_generation != discovery.generation
            || !binding.identity.is_object()
            || binding.issued_at_ms < 1
            || envelope.signature_hex.len() != 128
            || !envelope
                .signature_hex
                .bytes()
                .all(|c| c.is_ascii_hexdigit())
        {
            return None;
        }
        let id = Uuid::new_v4().to_string();
        let frame = json!({
            "handshake": {
                "protocol":PROTOCOL_V1, "capabilities":[cli_pairing(), AUDIENCE],
                "generation":discovery.generation, "instanceId":discovery.instance_id, "leaseToken":proof
            },
            "statementDelivery": { "requestId":id, "challenge":binding.challenge, "page":page }
        });
        (serde_json::to_vec(&frame).ok()?.len() <= MAX_FRAME_BYTES).then_some(Self {
            id,
            digest,
            frame,
        })
    }

    fn received(&self, reply: &Value) -> bool {
        *reply
            == json!({"ok":true,"requestId":self.id,"seq":"0",
            "result":{"status":"received","pageSha256":self.digest}})
    }
}

fn failed(code: u8, message: &str) -> ExitCode {
    emit_json_and_exit(&json!({"ok":false,"error":{"messageKey":message}}), code)
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let Some(path) = profile(args) else {
        return failed(2, "cli.billingDeliveryInput");
    };
    let Ok(discovery) = find_discovery(Some(path)) else {
        return failed(5, "cli.billingDeliveryUnavailable");
    };
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return failed(2, "cli.billingDeliveryInput");
    }
    let Some(input) = Deposit::read(stdin.lock(), &discovery) else {
        return failed(2, "cli.billingDeliveryInput");
    };
    let Ok(reply) = send_framed_request(&discovery.endpoint, &input.frame) else {
        return failed(6, "cli.billingDeliveryCheckDesktop");
    };
    if input.received(&reply) {
        emit_json_and_exit(&json!({"ok":true,"status":"received","applied":false}), 0)
    } else if reply["ok"] == false
        && reply["requestId"] == "denied"
        && reply["error"]["messageKey"] == "orch.error.billingDeliveryDenied"
    {
        failed(3, "cli.billingDeliveryDenied")
    } else {
        failed(6, "cli.billingDeliveryCheckDesktop")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn discovery() -> DiscoveryFile {
        DiscoveryFile {
            cli_pairing: cli_pairing(),
            protocol: PROTOCOL_V1.into(),
            generation: "g".into(),
            instance_id: "i".into(),
            endpoint: "unused".into(),
            transport: "unused".into(),
        }
    }

    fn wire(page: &str) -> String {
        let payload = json!({"challenge":Uuid::new_v4().to_string(),"pageSha256":sha256_hex(page),
            "profileGeneration":"g","identity":{},"issuedAtMs":7})
        .to_string();
        let envelope = json!({"payload":payload,"signatureHex":"aa".repeat(64)});
        format!("{envelope}\r\n{page}")
    }

    #[test]
    fn r521_delivery_rejects_argv_secrets_implicit_profiles_and_proxy_leases() {
        let path = if cfg!(windows) { r"C:\qa" } else { "/qa" };
        let mut args = ["--profile-dir", path, "--delivery-stdin", "--json"]
            .map(str::to_owned)
            .to_vec();
        assert_eq!(profile(&args), Some(path));
        for disallowed in [
            "--lease-stdin",
            "--body",
            "--body-file",
            "--retry-request",
            "--full",
            "--lease-token",
        ] {
            args.push(disallowed.into());
            assert!(profile(&args).is_none());
            args.pop();
        }
        args[2] = "--lease-stdin".into();
        assert!(profile(&args).is_none());
        args[2] = "--delivery-stdin".into();
        args[1] = "relative".into();
        assert!(profile(&args).is_none());
    }

    #[test]
    fn r521_delivery_frames_preserve_line_endings_and_refuse_different_generation_or_digest() {
        let mut d = discovery();
        let page = "page\r\ninvoice\r\n";
        let raw = wire(page);
        let input = Deposit::read(raw.as_bytes(), &d).unwrap();
        assert_eq!(input.frame["statementDelivery"]["page"], page);
        for field in ["request", "proof", "receiptQuery", "receiptVerifier"] {
            assert!(input.frame.get(field).is_none());
        }
        for text in [
            wire("x\n"),
            wire("x\ny"),
            wire("x\n\n"),
            wire(&"x\n".repeat(18)),
            wire(&format!("x\n{}\n", "y".repeat(ENVELOPE + 1))),
            raw.replace("invoice", "change"),
            raw.replace("\r\n", "\n"),
        ] {
            assert!(Deposit::read(text.as_bytes(), &d).is_none());
        }
        d.generation = "other".into();
        assert!(Deposit::read(raw.as_bytes(), &d).is_none());
    }

    #[test]
    fn r521_delivery_receipt_requires_the_exact_page_and_request_without_extras() {
        let input = Deposit::read(wire("page\ninvoice\n").as_bytes(), &discovery()).unwrap();
        let good = json!({"ok":true,"seq":"0","requestId":input.id,"result":{
            "status":"received","pageSha256":input.digest}});
        assert!(input.received(&good));
        for field in [
            "/requestId",
            "/result/status",
            "/result/pageSha256",
            "/ok",
            "/seq",
        ] {
            let mut forged = good.clone();
            *forged.pointer_mut(field).unwrap() = json!("applied");
            assert!(!input.received(&forged));
        }
        let mut forged = good;
        forged["result"]["payload"] = json!("untrusted");
        assert!(!input.received(&forged));
    }
}
