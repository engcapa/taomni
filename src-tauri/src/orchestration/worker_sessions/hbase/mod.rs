//! One public status flag in a nonproduction cluster. The separately
//! deployed HTTPS reader checks native HBase permissions before and after
//! the typed Get. It exposes no interactive shell or query operation.
#[cfg(any(target_os = "linux", test))]
use super::Projection;
use super::{
    Engine, Result, Review, Scope,
    catalog::{Target, identifier},
    denied,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

#[cfg(target_os = "linux")]
mod transport;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

const PATH: &str = "/taomni/hbase/v1/flag";

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    pub service_id: String,
    pub namespace: String,
    pub table: String,
    pub row: String,
    pub family: String,
    pub qualifier: String,
    pub certificate_sha256: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root_sha256: Option<String>,
}

fn hex_pin(value: &str, length: usize) -> bool {
    value.len() == length
        && value.bytes().any(|v| v != b'0')
        && value
            .bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
}

impl Pin {
    pub(super) fn valid(&self, t: &Target) -> bool {
        t.engine == Engine::Hbase
            && t.server_major == 0
            && t.database.is_empty()
            && t.schema.is_empty()
            && t.table.is_empty()
            && t.columns.is_empty()
            && t.mysql.is_none()
            && t.redis.is_none()
            && !t.host.contains(':')
            && !matches!(
                t.principal.as_str(),
                "root" | "admin" | "hbase" | "administrator"
            )
            && !matches!(self.namespace.as_str(), "hbase" | "default" | "system")
            && [
                &self.namespace,
                &self.table,
                &self.row,
                &self.family,
                &self.qualifier,
            ]
            .iter()
            .all(|x| identifier(x))
            && hex_pin(&self.service_id, 32)
            && hex_pin(&self.certificate_sha256, 64)
            && self.root_sha256.as_ref().is_none_or(|v| hex_pin(v, 64))
    }

    // A given service and credential are provisioned for one exact cell.
    // The proof includes the expected principal but no Vault reference.
    fn digest(&self, t: &Target) -> String {
        let raw = [
            "taomni.hbase.flag.v1",
            &self.service_id,
            &t.environment,
            &t.principal,
            &self.namespace,
            &self.table,
            &self.row,
            &self.family,
            &self.qualifier,
        ]
        .join("\0");
        hex::encode(Sha256::digest(raw.as_bytes()))
    }

    pub(super) fn preview(&self, t: &Target) -> Value {
        json!({"id":t.id,"targetRef":t.digest(),"engine":t.engine,"environment":t.environment,
          "host":t.host,"port":t.port,"principal":t.principal,"hbase":self,"scopeSha256":self.digest(t)})
    }

    pub(super) fn session(&self, options: &Value) -> bool {
        options["hbaseConnectionMode"] == "rest"
            && options["dbSsl"] == true
            && options["hbaseRestPath"] == PATH
            && options["hbaseNamespace"] == self.namespace
            && options.get("hbaseAuthMethod").is_none_or(|v| v == "simple")
            && [
                "hbaseZkQuorum",
                "hbaseZkRoot",
                "hbaseEffectiveUser",
                "hbasePrincipal",
                "hbaseServicePrincipal",
                "hbaseKeytabPath",
                "hbaseKrb5ConfPath",
                "hbaseSitePath",
                "jumpSessionId",
                "proxyCommand",
            ]
            .iter()
            .all(|key| options.get(*key).is_none_or(|v| v == "" || v.is_null()))
            && ["remoteForwards", "dynamicForwards"].iter().all(|key| {
                options["networkSettings"]
                    .get(*key)
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
            })
    }
}

#[cfg(target_os = "linux")]
pub(super) fn bind(
    owner: &super::OrchestrationService,
    review: &Review,
    digest: &str,
    token: &str,
) -> Result<()> {
    let _reader = review.gate.lock().map_err(|_| denied())?;
    let remote = review.remote().map_err(|_| denied())?;
    let source = &remote.source;
    if review.access.scope != Scope::HbaseFlag
        || source.target.scope() != Scope::HbaseFlag
        || !source.needs_reader
        || digest != source.target.digest()
    {
        return Err(denied());
    }
    source.check()?;
    let vault = source.vault.upgrade().ok_or_else(denied)?;
    vault
        .bind_hbase_reader(digest, token, || {
            source.secret.check_current().ok()?;
            let saved = source.session.lock_current().ok()?;
            let store = owner.store_guard().ok()?;
            review.verify(owner, &store).ok()?;
            let gate = owner
                .authority_guard(super::COMMAND, review.access.vault)
                .ok()?;
            (super::now_ms() < review.expires).then_some((saved, store, gate))
        })
        .map_err(|_| denied())
}

pub(super) struct Flag {
    review: String,
    target: String,
    enabled: bool,
}

impl Flag {
    pub(super) fn belongs_to(&self, review: &Review) -> bool {
        self.review == review.token && review.access.scope == Scope::HbaseFlag
    }

    pub(super) fn response(&self, target: &Target, id: &str) -> Result<Value> {
        if target.scope() != Scope::HbaseFlag
            || target.digest() != self.target
            || target.hbase.as_ref().is_none_or(|pin| !pin.valid(target))
        {
            return Err(denied());
        }
        Ok(json!({"operationId":id,"action":super::HBASE_GET,"value":self.enabled}))
    }
}

#[cfg(any(test, target_os = "linux"))]
fn parse(body: &[u8], nonce: &str, target: &Target, ticket: &str) -> Result<Projection> {
    let pin = target
        .hbase
        .as_ref()
        .filter(|pin| pin.valid(target))
        .ok_or_else(denied)?;
    if ticket.is_empty() || !hex_pin(nonce, 32) || body.len() != 100 {
        return Err(denied());
    }
    let prefix = format!("{nonce} {} ", pin.digest(target));
    let enabled = match body.strip_prefix(prefix.as_bytes()) {
        Some(b"1\n") => true,
        Some(b"0\n") => false,
        _ => return Err(denied()),
    };
    Ok(Projection::HbaseFlag(Flag {
        review: ticket.to_owned(),
        target: target.digest(),
        enabled,
    }))
}

#[cfg(all(test, target_os = "linux"))]
pub(super) fn sample(target: &Target, token: &str, enabled: bool) -> Projection {
    let nonce = "e".repeat(32);
    let digest = target.hbase.as_ref().unwrap().digest(target);
    let line = format!("{nonce} {digest} {}\n", u8::from(enabled));
    parse(line.as_bytes(), &nonce, target, token).unwrap()
}

#[cfg(test)]
mod tests;
