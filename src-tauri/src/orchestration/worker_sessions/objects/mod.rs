//! Approval covers one exact object or a bounded listing below one prefix.
//! No environment credentials, session pool, continuation or link is exposed.
use super::{
    Engine, Result, Scope,
    catalog::{self, Target},
    unavailable,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod fields;
pub(super) mod inspection;
pub(super) mod paths;
pub(super) use fields::Fields;
mod listing;
#[cfg(target_os = "linux")]
mod transport;
use listing::Listing;
#[cfg(target_os = "linux")]
pub(super) use transport::read;

#[cfg(all(test, target_os = "linux"))]
pub(super) mod tests;
#[cfg(all(test, target_os = "linux"))]
pub(super) use fields::sample;
#[cfg(test)]
thread_local! {
    pub(in crate::orchestration::worker_sessions) static CATALOG:std::cell::RefCell<Option<String>>= const {std::cell::RefCell::new(None)};
}

pub(super) fn configured() -> Result<Vec<Target>> {
    #[cfg(test)]
    if let Some(raw) = CATALOG.with(|v| v.borrow().clone()) {
        return catalog::parse(&raw);
    }
    catalog::parse(&std::env::var("TAOMNI_ORCH_STORAGE_CATALOG").map_err(|_| unavailable())?)
}

const MAX_BODY: u64 = 16 * 1024 * 1024;
pub(super) const MAX_SIZE: u64 = 5 * 1024 * 1024 * 1024 * 1024;

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub(super) enum Provider {
    Aws,
    Minio,
    Azure,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Expected {
    bytes: u64,
    sha256: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Pin {
    provider: Provider,
    bucket: String,
    prefix: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    list: Option<listing::Limits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    region: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expected_owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    root_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    verify: Option<Expected>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "fields::explicit"
    )]
    fields: Option<Vec<fields::Column>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "paths::explicit"
    )]
    paths: Option<paths::Set>,
}

fn digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn label(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && !s.contains("--")
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}
fn component(s: &str) -> bool {
    !matches!(s, "" | "." | "..")
        && s.len() <= 128
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
fn blank(options: &Value, fields: &[&str]) -> bool {
    fields
        .iter()
        .all(|key| options[*key].is_null() || options[*key] == "")
}

impl Pin {
    pub(super) fn scope(&self) -> Scope {
        if self.paths.is_some() {
            Scope::ObjectPaths
        } else if self.list.is_some() {
            Scope::ObjectList
        } else if self.fields.is_some() {
            Scope::ObjectFields
        } else if self.verify.is_some() {
            Scope::ObjectVerify
        } else {
            Scope::ObjectSize
        }
    }

    // A single saved credential is bound to one origin, region, bucket
    // and prefix even if the operator provisions more than one key.
    pub(super) fn origin(
        &self,
    ) -> (
        Provider,
        &Option<String>,
        &Option<String>,
        &Option<String>,
        &str,
        &str,
    ) {
        (
            self.provider,
            &self.region,
            &self.expected_owner,
            &self.root_sha256,
            &self.bucket,
            &self.prefix,
        )
    }

    pub(super) fn valid(&self, t: &Target) -> bool {
        if !(3..=63).contains(&self.bucket.len())
            || !label(&self.bucket)
            || self.bucket.starts_with("xn--")
            || (self.fields.is_some() && !fields::valid(self))
            || (self.paths.is_some() && !paths::valid(self))
            || !self.prefix.ends_with('/')
            || !match (&self.key, &self.list) {
                (Some(key), None) => {
                    key.len() <= 512
                        && key.starts_with(&self.prefix)
                        && key.split('/').all(component)
                }
                (None, Some(limits)) => self.verify.is_none() && limits.valid(&self.prefix),
                _ => false,
            }
            || self
                .verify
                .as_ref()
                .is_some_and(|v| v.bytes > MAX_BODY || !digest(&v.sha256))
            || !(3..=64).contains(&t.principal.len())
            || !t.principal.bytes().all(|b| b.is_ascii_alphanumeric())
            || matches!(
                t.principal.to_ascii_lowercase().as_str(),
                "admin" | "minioadmin" | "root"
            )
        {
            return false;
        }
        match self.provider {
            Provider::Aws => {
                t.engine == Engine::S3
                    && t.port == 443
                    && self.root_sha256.is_none()
                    && t.principal.len() == 20
                    && t.principal.starts_with("AKIA")
                    && t.principal
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                    && self
                        .expected_owner
                        .as_deref()
                        .is_some_and(|o| o.len() == 12 && o.bytes().all(|b| b.is_ascii_digit()))
                    && self.region.as_deref().is_some_and(|region| {
                        label(region)
                            && region.len() <= 32
                            && t.host == format!("{}.s3.{region}.amazonaws.com", self.bucket)
                    })
            }
            Provider::Minio => {
                t.engine == Engine::S3
                    && self.expected_owner.is_none()
                    && self
                        .region
                        .as_deref()
                        .is_some_and(|v| label(v) && v.len() <= 32)
                    && self.root_sha256.as_deref().is_some_and(digest)
                    && !t.host.contains(':')
                    && !t.host.ends_with(".amazonaws.com")
                    && !t.host.ends_with(".windows.net")
            }
            Provider::Azure => {
                t.engine == Engine::Azure
                    && t.port == 443
                    && self.region.is_none()
                    && self.root_sha256.is_none()
                    && self.expected_owner.is_none()
                    && t.principal.len() <= 24
                    && t.principal == t.principal.to_ascii_lowercase()
                    && t.host == format!("{}.blob.core.windows.net", t.principal)
            }
        }
    }

    pub(super) fn preview(&self, t: &Target) -> Value {
        // The access key ID and secret references stay inside the host.
        json!({"id":t.id,"engine":t.engine,"environment":t.environment,"host":t.host,
               "port":t.port,"object":self,"targetRef":t.digest()})
    }

    fn origin_url(&self, t: &Target) -> String {
        if let Provider::Aws = self.provider {
            return format!(
                "https://s3.{}.amazonaws.com",
                self.region.as_deref().unwrap_or_default()
            );
        }
        if t.port == 443 {
            format!("https://{}", t.host)
        } else {
            format!("https://{}:{}", t.host, t.port)
        }
    }

    pub(super) fn session(
        &self,
        db: &rusqlite::Connection,
        t: &Target,
        id: &str,
        reference: &str,
    ) -> std::result::Result<(), String> {
        // The storage editor persists the endpoint in options_json. The
        // generic host, port and username fields do not select an OSS route.
        let value: String = db
            .query_row(
                r#"SELECT options_json FROM sessions WHERE id=?1 AND session_type=?2
            AND auth_method='"Password"' AND length(CAST(options_json AS BLOB))<=65536
            AND NOT EXISTS(SELECT 1 FROM json_tree(options_json)
                 WHERE key IS NOT NULL GROUP BY parent,key HAVING count(*)>1)"#,
                rusqlite::params![id, t.engine.session_type()],
                |r| r.get(0),
            )
            .map_err(|_| "unavailable")?;
        let o: Value = serde_json::from_str(&value).map_err(|_| "unavailable")?;
        let n = &o["networkSettings"];
        if !o.is_object()
            || !blank(
                &o,
                &[
                    "password",
                    "passwordRef",
                    "sessionToken",
                    "awsProfile",
                    "accountKey",
                    "connectionString",
                    "sasToken",
                    "proxyCommand",
                    "jumpSessionId",
                ],
            )
            || (!n.is_null()
                && (!n.is_object()
                    || !matches!(n["proxyKind"].as_str(), Some("" | "none"))
                    || !blank(n, &["jumpSessionId", "proxyCommand"])
                    || ["localForwards", "remoteForwards", "dynamicForwards"]
                        .iter()
                        .any(|k| {
                            n.get(*k)
                                .is_some_and(|v| !v.as_array().is_some_and(Vec::is_empty))
                        })))
        {
            return Err("unavailable".into());
        }
        let endpoint = self.origin_url(t);
        let exact = o["endpoint"] == endpoint || o["endpoint"] == format!("{endpoint}/");
        let ok = match self.provider {
            Provider::Aws | Provider::Minio => {
                let aws = self.provider == Provider::Aws;
                o["provider"] == if aws { "aws" } else { "minio" }
                    && o["awsAuth"] == "keys"
                    && o["secretAccessKey"] == reference
                    && o["accessKeyId"] == t.principal
                    && o["region"].as_str() == self.region.as_deref()
                    && o["pathStyle"] == !aws
                    && o["defaultBucket"] == self.bucket
                    && blank(&o, &["azureAuth", "azureBearerToken"])
                    && (exact || (aws && blank(&o, &["endpoint"])))
            }
            Provider::Azure => {
                o["provider"] == "azure"
                    && o["azureAuth"] == "bearer"
                    && o["azureBearerToken"] == reference
                    && o["accountName"] == t.principal
                    && o["defaultContainer"] == self.bucket
                    && blank(&o, &["secretAccessKey", "accessKeyId", "awsAuth"])
                    && (blank(&o, &["endpointSuffix"]) || o["endpointSuffix"] == "core.windows.net")
                    && (exact || blank(&o, &["endpoint"]))
            }
        };
        if !ok {
            return Err("unavailable".into());
        }
        Ok(())
    }
}
