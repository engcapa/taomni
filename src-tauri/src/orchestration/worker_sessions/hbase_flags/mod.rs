//! Independently allowlisted public readiness flags. The Worker has no
//! row selector. A consent names the ordered set and its original service.
use super::{
    Engine, Failure, OrchestrationService, Projection, Review, Scope,
    catalog::{Target, identifier},
    denied,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

#[cfg(target_os = "linux")]
mod binding;
#[cfg(target_os = "linux")]
mod protocol;
#[cfg(target_os = "linux")]
mod transport;
#[cfg(target_os = "linux")]
pub(super) use binding::{Binding, bind};
#[cfg(all(test, target_os = "linux"))]
pub(super) use transport::cancel_probe;
#[cfg(target_os = "linux")]
pub(super) use transport::read;
pub(super) const PATH: &str = "/taomni/hbase/v2/flags";

fn hex_pin(s: &str, n: usize) -> bool {
    s.len() == n
        && s.bytes().any(|v| v != b'0')
        && s.bytes()
            .all(|v| v.is_ascii_hexdigit() && !v.is_ascii_uppercase())
}
fn uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok_and(|v| {
        v.to_string() == id && v.get_version_num() == 4 && v.get_variant() == uuid::Variant::RFC4122
    })
}
fn prefixed(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix).is_some_and(identifier) && name.len() <= 48
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Cell {
    name: String,
    row: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    service_id: String,
    cluster_id: String,
    root_sha256: String,
    certificate_sha256: String,
    token_sha256: String,
    principal_sha256: String,
    pub namespace: String,
    table: String,
    family: String,
    qualifier: String,
    cells: Vec<Cell>,
}
impl Pin {
    fn valid(&self) -> bool {
        let hashes = [
            &self.root_sha256,
            &self.certificate_sha256,
            &self.token_sha256,
            &self.principal_sha256,
        ];
        let mut rows = BTreeSet::new();
        let mut names = BTreeSet::new();
        hex_pin(&self.service_id, 32)
            && uuid(&self.cluster_id)
            && hashes.iter().all(|v| hex_pin(v, 64))
            && hashes.into_iter().collect::<BTreeSet<_>>().len() == 4
            && prefixed(&self.namespace, "public_")
            && prefixed(&self.table, "flags_")
            && self.family == "pub"
            && self.qualifier == "enabled"
            && (2..=8).contains(&self.cells.len())
            && self.cells.iter().all(|c| {
                prefixed(&c.name, "status_")
                    && c.name.len() <= 32
                    && prefixed(&c.row, "flag_")
                    && rows.insert(&c.row)
                    && names.insert(&c.name)
            })
    }

    // The operator computes this independently from the immutable deployment.
    // No component of the query is taken from the HTTP request.
    fn digest(&self, t: &Target) -> String {
        let port = t.port.to_string();
        let mut fields: Vec<&str> = vec![
            "taomni.hbase.flags.v2",
            &self.service_id,
            &t.host,
            &port,
            &t.environment,
            &self.cluster_id,
            &t.principal,
            &self.principal_sha256,
            &self.namespace,
            &self.table,
            &self.family,
            &self.qualifier,
            &self.root_sha256,
            &self.certificate_sha256,
            &self.token_sha256,
        ];
        for item in &self.cells {
            fields.extend([item.name.as_str(), item.row.as_str()]);
        }
        hex::encode(Sha256::digest(fields.join("\0").as_bytes()))
    }

    pub(super) fn preview(&self, t: &Target) -> Value {
        json!({"id":t.id,"targetRef":t.digest(),"engine":"hbase","classification":"public",
            "environment":t.environment,"host":t.host,"port":t.port,"principal":t.principal,
            "hbaseFlags":self,"scopeSha256":self.digest(t)})
    }
    pub(super) fn session(&self, options: &Value) -> bool {
        options["hbaseConnectionMode"] == "rest"
            && options["hbaseRestPath"] == PATH
            && options["hbaseNamespace"] == self.namespace
            && options["hbaseAuthMethod"] == "simple"
            && options["dbSsl"] == true
            && [
                "hbaseZkQuorum",
                "hbaseZkRoot",
                "hbaseEffectiveUser",
                "hbasePrincipal",
                "hbaseServicePrincipal",
                "hbaseKeytabPath",
                "hbaseKrb5ConfPath",
                "hbaseSitePath",
                "proxyCommand",
                "jumpSessionId",
                "privateKey",
                "privateKeyRef",
                "passphraseRef",
                "keyPassphrase",
                "dbDatabase",
                "dbCatalog",
                "dbRedisIndex",
                "dbInstance",
                "dbDriver",
                "dbHttpPort",
            ]
            .iter()
            .all(|k| options.get(*k).is_none_or(|v| v == "" || v.is_null()))
            && ["remoteForwards", "dynamicForwards"].iter().all(|k| {
                options["networkSettings"]
                    .get(*k)
                    .is_none_or(|v| v.as_array().is_some_and(Vec::is_empty))
            })
    }
}
pub(super) fn requested<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Pin>, D::Error> {
    let pin = Pin::deserialize(d)?;
    if !pin.valid() {
        return Err(serde::de::Error::custom(
            "invalid HBase public status registration",
        ));
    }
    Ok(Some(pin))
}

pub(super) fn overlaps(one: &Target, other: &Target) -> bool {
    one.hbase_flags.as_ref().is_some_and(|p| {
        one.host.eq_ignore_ascii_case(&other.host)
            && (one.port == other.port
                || other.engine == Engine::Hbase
                || one.principal.eq_ignore_ascii_case(&other.principal))
            || other.engine == Engine::Hbase && one.principal.eq_ignore_ascii_case(&other.principal)
            || other.hbase.as_ref().is_some_and(|cell| {
                p.service_id == cell.service_id || p.certificate_sha256 == cell.certificate_sha256
            })
            || other.hbase_flags.as_ref().is_some_and(|other| {
                p.service_id == other.service_id
                    || p.cluster_id == other.cluster_id
                    || p.certificate_sha256 == other.certificate_sha256
                    || p.token_sha256 == other.token_sha256
                    || p.principal_sha256 == other.principal_sha256
            })
    })
}
pub(super) fn approved(t: &Target) -> Result<&Pin, Failure> {
    let pin = t
        .hbase_flags
        .as_ref()
        .filter(|p| p.valid())
        .ok_or(Failure::Permissions)?;
    if t.engine != Engine::Hbase
        || !matches!(t.environment.as_str(), "test" | "development")
        || t.hbase.is_some()
        || t.port != 9443
        || t.server_major != 0
        || t.mysql.is_some()
        || t.redis.is_some()
        || !t.schema.is_empty()
        || !t.database.is_empty()
        || !t.table.is_empty()
        || !t.columns.is_empty()
        || !prefixed(&t.principal, "hb_")
        || !super::catalog::host(&t.host)
        || t.host.len() > 63
        || !t.host.contains('.')
        || t.host.contains(':')
        || !t
            .host
            .rsplit('.')
            .next()
            .is_some_and(|part| part.bytes().any(|v| v.is_ascii_lowercase()))
    {
        return Err(Failure::Permissions);
    }
    Ok(pin)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Consent {
    confirmed: bool,
    public_flags_only: bool,
    use_vault_service_token: bool,
    service_side_login: bool,
    independent_reads: bool,
    flags_owner: String,
    target_ref: String,
    scope_sha256: String,
    hbase_flags: Pin,
}
pub(super) fn consent<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Consent>, D::Error> {
    Consent::deserialize(d).map(Some)
}
pub(super) fn confirm(
    owner: &OrchestrationService,
    review: &Review,
    choice: Option<&Consent>,
) -> super::Result<Option<String>> {
    if review.access.scope != Scope::HbaseFlags {
        return if choice.is_none() {
            Ok(None)
        } else {
            Err(denied())
        };
    }
    let c = choice.ok_or_else(denied)?;
    let remote = review.remote().map_err(|_| denied())?;
    let target = &remote.source.target;
    let pin = approved(target).map_err(|_| denied())?;
    let reference = target.digest();
    if remote.source.needs_reader
        || !c.confirmed
        || !c.public_flags_only
        || !c.use_vault_service_token
        || !c.service_side_login
        || !c.independent_reads
        || c.target_ref != reference
        || c.scope_sha256 != pin.digest(target)
        || &c.hbase_flags != pin
    {
        return Err(denied());
    }
    remote.selection_grant.as_ref().ok_or_else(denied)?.accept(
        owner,
        Scope::HbaseFlags,
        &c.flags_owner,
    )?;
    Ok(Some(reference))
}

pub(super) struct Observation {
    ticket: zeroize::Zeroizing<String>,
    reference: String,
    operation: String,
    values: Vec<bool>,
}
impl Observation {
    fn checked(ticket: &str, t: &Target, id: &str, bits: &[u8]) -> Result<Self, Failure> {
        let pin = approved(t)?;
        if ticket.is_empty()
            || !uuid(id)
            || bits.len() != pin.cells.len()
            || !bits.iter().all(|v| matches!(v, b'0' | b'1'))
        {
            return Err(Failure::Unconfirmed);
        }
        Ok(Self {
            ticket: zeroize::Zeroizing::new(ticket.to_owned()),
            reference: t.digest(),
            operation: id.to_owned(),
            values: bits.iter().map(|v| *v == b'1').collect(),
        })
    }
    #[cfg(all(test, target_os = "linux"))]
    pub(super) fn sample(ticket: &str, t: &Target, id: &str, bits: &[u8]) -> Result<Self, Failure> {
        Self::checked(ticket, t, id, bits)
    }
    pub(super) fn response(&self, t: &Target, id: &str) -> super::Result<Value> {
        let pin = approved(t).map_err(|_| denied())?;
        if self.reference != t.digest()
            || self.operation != id
            || self.values.len() != pin.cells.len()
        {
            return Err(denied());
        }
        let flags: Vec<_> = pin
            .cells
            .iter()
            .zip(&self.values)
            .map(|(cell, value)| json!({"name":cell.name,"value":value}))
            .collect();
        Ok(json!({"operationId":id,"action":super::HBASE_FLAGS,"flags":flags}))
    }
}
pub(super) fn bound(review: &Review, projection: &Projection) -> bool {
    match projection {
        Projection::HbaseFlags(o) => {
            review.access.scope == Scope::HbaseFlags
                && o.ticket.as_str() == review.token
                && review.remote().is_ok_and(|remote| {
                    remote.source.target.digest() == o.reference
                        && remote
                            .selection_grant
                            .as_ref()
                            .is_some_and(|grant| grant.belongs_to(Scope::HbaseFlags, &o.operation))
                })
        }
        _ => review.access.scope != Scope::HbaseFlags,
    }
}
#[cfg(all(test, target_os = "linux"))]
pub(super) fn example() -> Value {
    let pin = json!({"serviceId":"25b6d9671f6c460d9d1f921bdf8051db",
        "clusterId":"1d85eaa6-a721-4d08-b497-9896982434ea",
        "rootSha256":"b".repeat(64),"certificateSha256":"c".repeat(64),
        "tokenSha256":hex::encode(Sha256::digest("a".repeat(64).as_bytes())),
        "principalSha256":hex::encode(Sha256::digest(b"hb_watch@EXAMPLE.TEST")),
        "namespace":"public_qa","table":"flags_demo","family":"pub","qualifier":"enabled",
        "cells":[{"name":"status_build","row":"flag_alpha"},{"name":"status_tests","row":"flag_beta"}]});
    json!({"id":"hb_demo","sessionId":"feab64e5-9bdb-43ec-b9dd-c92a5154e97f",
        "credentialId":"9cb3e4a7-a9f4-4400-88c8-0adb1ec84786","engine":"hbase",
        "environment":"test","classification":"public","host":"flags.invalid","port":9443,
        "principal":"hb_watch","hbaseFlags":pin})
}
