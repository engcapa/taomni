//! A bounded public note in a dedicated read-only SFTP root. A read
//! alone produces a quarantined, untrusted value and no worker output.
use super::super::{Engine, Failure, Projection, Review, Scope, catalog::Target};
use super::{Pin, SessionChannel, current, release, sftp};
use crate::orchestration::{
    executor::EphemeralSecretFilter, search_projection::restricted, worker_sessions as sessions,
};
use Failure::{Failed, Permissions, Revoked, Unconfirmed};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt};
use uuid::Uuid;
use zeroize::Zeroizing;

type Result<T> = std::result::Result<T, Failure>;
pub(super) const PATH: &str = "/public.txt";

fn acceptable(text: &str, vault: u64) -> bool {
    let folded = Zeroizing::new(text.to_ascii_lowercase());
    !text.trim().is_empty()
        && (1..=4096).contains(&text.len())
        && text.split_terminator('\n').count() <= 64
        && text.split_terminator('\n').all(|line| line.len() <= 256)
        && text.chars().all(|c| {
            matches!(c,'\n'|' '..='~'|'\u{3001}'..='\u{301f}'|'\u{ff01}'..='\u{ff5e}')
                || c.is_alphanumeric()
                    && !matches!(c, '\u{115f}' | '\u{1160}' | '\u{3164}' | '\u{ffa0}')
        })
        && !text.contains('@')
        && !text.contains("://")
        && ![
            "vault:",
            "bearer ",
            "basic ",
            "-----begin ",
            "cookie:",
            "password=",
            "api_key=",
            "token=",
            "authorization:",
            "ghp_",
            "github_pat_",
            "sk-proj-",
            "xoxb-",
            "aiza",
        ]
        .iter()
        .any(|word| folded.contains(*word))
        && !folded
            .as_bytes()
            .windows(38)
            .any(|w| w.starts_with(b"lease-") && w[6..].iter().all(u8::is_ascii_hexdigit))
        && !restricted(text, &EphemeralSecretFilter::new(vault, vec![]))
}

async fn consume(
    reader: &mut (impl AsyncRead + Unpin),
    pin: &Pin,
    vault: u64,
) -> Result<Zeroizing<String>> {
    if !pin.valid(Engine::Sftp) || pin.public_text.is_none() {
        return Err(Revoked);
    }
    let size = usize::try_from(pin.bytes.ok_or(Revoked)?).map_err(|_| Revoked)?;
    if !(1..=4096).contains(&size) {
        return Err(Revoked);
    }
    let mut bytes = Zeroizing::new([0_u8; 4097]);
    let mut used = 0;
    loop {
        let n = reader
            .read(&mut bytes[used..=size])
            .await
            .map_err(|_| Unconfirmed)?;
        if n == 0 {
            break;
        }
        used += n;
        if used > size {
            return Err(Failed);
        }
    }
    if used != size
        || hex::encode(Sha256::digest(&bytes[..used]))
            != pin.file_sha256.as_deref().ok_or(Revoked)?
    {
        return Err(Failed);
    }
    let text = std::str::from_utf8(&bytes[..used]).map_err(|_| Failed)?;
    if !acceptable(text, vault) {
        return Err(Failed);
    }
    Ok(Zeroizing::new(text.to_owned()))
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::orchestration::worker_sessions) struct Authorization {
    pub(in crate::orchestration::worker_sessions) proof: String,
    pub(in crate::orchestration::worker_sessions) at: i64,
}

pub(in crate::orchestration::worker_sessions) struct Text {
    target: String,
    approval: String,
    dispatch: String,
    acquisition: Uuid,
    stamp: release::Stamp,
    body: Zeroizing<String>,
    state: Stage,
}

enum Stage {
    Captured,
    Held {
        operation: String,
        ticket: Option<Uuid>,
    },
    Confirmed {
        operation: String,
        authorization: Authorization,
    },
    Released {
        operation: String,
        authorization: Authorization,
    },
}

impl Text {
    fn captured(
        review: &Review,
        stamp: release::Stamp,
        body: Zeroizing<String>,
    ) -> Result<Projection> {
        if review
            .remote()?
            .source
            .contains_login(&body)
            .map_err(|_| Revoked)?
        {
            return Err(Failed);
        }
        let value = Self {
            target: review.resource.digest(),
            approval: review.token.clone(),
            dispatch: review.access.dispatch.clone(),
            acquisition: Uuid::new_v4(),
            stamp,
            body,
            state: Stage::Captured,
        };
        if !value.belongs_to(review) {
            return Err(Revoked);
        }
        Ok(Projection::PublicText(Box::new(value)))
    }

    fn digest(&self) -> String {
        hex::encode(Sha256::digest(self.body.as_bytes()))
    }

    fn matches(&self, target: &Target) -> bool {
        target.scope() == Scope::SftpPublicText
            && self.target == target.digest()
            && target.ssh.as_ref().is_some_and(|pin| {
                pin.valid(Engine::Sftp)
                    && pin.public_text.is_some()
                    && pin.bytes == Some(self.body.len() as u64)
                    && pin.file_sha256.as_deref() == Some(self.digest().as_str())
            })
    }

    pub(in crate::orchestration::worker_sessions) fn belongs_to(&self, review: &Review) -> bool {
        self.dispatch == review.access.dispatch
            && self.approval == review.token
            && review.access.scope == Scope::SftpPublicText
            && self.target == review.resource.digest()
            && review
                .remote()
                .is_ok_and(|r| self.matches(&r.source.target))
            && acceptable(&self.body, review.access.vault)
    }

    pub(in crate::orchestration::worker_sessions) fn hold(
        &mut self,
        op: &str,
    ) -> sessions::Result<()> {
        if !matches!(self.state, Stage::Captured) {
            return Err(sessions::denied());
        }
        self.state = Stage::Held {
            operation: op.into(),
            ticket: None,
        };
        Ok(())
    }

    pub(in crate::orchestration::worker_sessions) fn view(
        &mut self,
        op: &str,
        review: &Review,
        expires: i64,
    ) -> sessions::Result<Value> {
        let Stage::Held { operation, ticket } = &mut self.state else {
            return Err(sessions::denied());
        };
        if operation.as_str() != op {
            return Err(sessions::denied());
        }
        // Every new display withdraws any older screen's ticket.
        let fresh = Uuid::new_v4();
        *ticket = Some(fresh);
        let remote = review.remote().map_err(|_| sessions::denied())?;
        Ok(
            json!({"status":"publicTextReview","operationId":op,"expiresAtMs":expires,
            "view":fresh.to_string(),"target":remote.source.target.preview(),
            "route":remote.route.choice,"agentId":review.access.agent,
            "text":self.body.as_str(),"bytes":self.body.len(),"sha256":self.digest()}),
        )
    }

    pub(in crate::orchestration::worker_sessions) fn approve(
        &mut self,
        op: &str,
        consent: &sessions::text_handoff::Consent,
        at: i64,
    ) -> sessions::Result<&Authorization> {
        let Stage::Held {
            operation,
            ticket: Some(token),
        } = &self.state
        else {
            return Err(sessions::denied());
        };
        if operation != op
            || token.to_string() != consent.view
            || self.target != consent.target_ref
            || !consent.confirmed
            || !consent.authorize_recheck
            || self.body.len() != consent.bytes
            || self.digest() != consent.sha256
        {
            return Err(sessions::denied());
        }
        let proof = hex::encode(Sha256::digest(
            json!([
                "taomni.sftp.public-text.v1",
                op,
                at,
                self.acquisition.to_string(),
                self.approval,
                self.dispatch,
                self.target,
                consent.view,
                self.body.len(),
                consent.sha256
            ])
            .to_string(),
        ));
        self.state = Stage::Confirmed {
            operation: op.into(),
            authorization: Authorization { proof, at },
        };
        self.authorization(op, false).ok_or_else(sessions::denied)
    }

    pub(in crate::orchestration::worker_sessions) fn held_for(&self, op: &str) -> bool {
        matches!(&self.state, Stage::Held { operation, .. } if operation == op)
    }

    pub(in crate::orchestration::worker_sessions) fn authorization(
        &self,
        op: &str,
        released: bool,
    ) -> Option<&Authorization> {
        match &self.state {
            Stage::Confirmed {
                operation,
                authorization,
            } if !released && operation == op => Some(authorization),
            Stage::Released {
                operation,
                authorization,
            } if released && operation == op => Some(authorization),
            _ => None,
        }
    }

    pub(in crate::orchestration::worker_sessions) fn checked(
        self,
        op: &str,
        review: &Review,
        other: Projection,
    ) -> Result<Projection> {
        let Projection::PublicText(mut other) = other else {
            return Err(Revoked);
        };
        if !matches!(other.state, Stage::Captured)
            || self.acquisition == other.acquisition
            || !self.belongs_to(review)
            || !other.belongs_to(review)
            || self.stamp != other.stamp
            || self.body.as_bytes() != other.body.as_bytes()
        {
            return Err(Revoked);
        }
        let Stage::Confirmed {
            operation,
            authorization,
        } = self.state
        else {
            return Err(Revoked);
        };
        if operation.as_str() != op {
            return Err(Revoked);
        }
        other.state = Stage::Released {
            operation,
            authorization,
        };
        Ok(Projection::PublicText(other))
    }

    pub(in crate::orchestration::worker_sessions) fn response(
        &self,
        target: &Target,
        op: &str,
    ) -> sessions::Result<Value> {
        if self.authorization(op, true).is_none() || !self.matches(target) {
            return Err(sessions::denied());
        }
        Ok(
            json!({"action":sessions::SFTP_TEXT,"operationId":op,"bytes":self.body.len(),
            "sha256":self.digest(),"untrustedPublicText":self.body.as_str()}),
        )
    }
}

pub(super) async fn read(
    channel: SessionChannel,
    pin: &Pin,
    review: &Arc<Review>,
) -> Result<Projection> {
    if review.access.scope != Scope::SftpPublicText
        || !pin.valid(Engine::Sftp)
        || pin.public_text.is_none()
        || review.remote()?.source.target.ssh.as_ref() != Some(pin)
    {
        return Err(Revoked);
    }
    let session = sftp::open(channel).await?;
    let before = release::inspect(&session, pin).await?;
    current(review).await?;
    let mut file = session.open(PATH).await.map_err(|_| Permissions)?;
    let stamp = (before.file_size, before.file_time);
    if release::file(&file.metadata().await.map_err(|_| Unconfirmed)?, pin)? != stamp {
        return Err(Revoked);
    }
    let body = consume(&mut file, pin, review.access.vault).await?;
    current(review).await?;
    if release::file(&file.metadata().await.map_err(|_| Unconfirmed)?, pin)? != stamp
        || release::inspect(&session, pin).await? != before
    {
        return Err(Revoked);
    }
    file.close().await.map_err(|_| Unconfirmed)?;
    session.close().await.map_err(|_| Unconfirmed)?;
    current(review).await?;
    let active = review.clone();
    tokio::task::spawn_blocking(move || Text::captured(&active, before, body))
        .await
        .map_err(|_| Revoked)?
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn sample(
    review: &Review,
    mut bytes: &[u8],
    root_size: u64,
) -> Result<Projection> {
    use russh_sftp::client::fs::Metadata;
    let pin = review.remote()?.source.target.ssh.as_ref().ok_or(Revoked)?;
    let policy = pin.public_text.as_ref().ok_or(Revoked)?;
    let root = Metadata {
        permissions: Some(0o40555),
        uid: Some(0),
        gid: Some(0),
        size: Some(root_size),
        mtime: Some(policy.root_modified_seconds),
        ..Default::default()
    };
    let file = Metadata {
        permissions: Some(0o100444),
        uid: Some(0),
        gid: Some(0),
        size: pin.bytes,
        mtime: Some(policy.file_modified_seconds),
        ..Default::default()
    };
    Text::captured(
        review,
        release::stamp(&root, &file, pin)?,
        consume(&mut bytes, pin, review.access.vault).await?,
    )
}

#[cfg(test)]
#[path = "public_text_tests.rs"]
mod tests;
