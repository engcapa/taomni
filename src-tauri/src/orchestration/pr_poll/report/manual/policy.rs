//! Shared GitHub read rate limit, separate manual proxy settings and
//! the read-only Vault binding. None are chosen by a worker or PR response.
use super::*;
use rusqlite::OptionalExtension;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const ROUTE: &str = "github.manual.route.v1";
const RETRY: &str = "github.watch.read.retry.v1";

fn setting(store: &OrchestrationStore, key: &str) -> Result<Option<String>> {
    store
        .conn
        .query_row("SELECT value_json FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })
        .optional()
        .map_err(|_| stale())
}

fn write(store: &OrchestrationStore, key: &str, value: &str, now: i64) -> Result<()> {
    store.conn.execute(
        "INSERT INTO settings(key,value_json,updated_at) VALUES(?1,?2,?3)
         ON CONFLICT(key) DO UPDATE SET value_json=excluded.value_json,updated_at=excluded.updated_at",
         params![key,value,now]
    ).map_err(|_|stale())?;
    Ok(())
}

pub(super) fn route(store: &OrchestrationStore) -> Result<Choice> {
    let route: Choice = setting(store, ROUTE)?
        .map(|raw| serde_json::from_str(&raw).map_err(|_| stale()))
        .transpose()?
        .unwrap_or_default();
    route.validate()?;
    Ok(route)
}

pub(super) fn persist(store: &OrchestrationStore, choice: &Choice, now: i64) -> Result<()> {
    choice.validate()?;
    write(
        store,
        ROUTE,
        &serde_json::to_string(choice).map_err(|_| stale())?,
        now,
    )
}

fn retry_time(store: &OrchestrationStore) -> Result<i64> {
    match setting(store, RETRY)? {
        None => Ok(0),
        Some(s) => s
            .parse::<i64>()
            .ok()
            .filter(|v| *v > 0 && v.to_string() == s)
            .ok_or_else(stale),
    }
}

pub(in crate::orchestration::pr_poll) fn blocked(
    store: &OrchestrationStore,
    now: i64,
) -> Result<bool> {
    Ok(retry_time(store)? > now)
}

pub(in crate::orchestration::pr_poll) fn record_backoff(
    store: &OrchestrationStore,
    due: i64,
    now: i64,
) -> Result<()> {
    let due = due.max(retry_time(store)?);
    if due <= now {
        return Err(stale());
    }
    write(store, RETRY, &due.to_string(), now)?;
    store
        .conn
        .execute(
            "INSERT INTO pr_poll_state(pr_key,due_ms)
         SELECT pr_key,?1 FROM pr_watches WHERE host='github.com' AND paused=0 AND terminated=0
         ON CONFLICT(pr_key) DO UPDATE SET due_ms=MAX(pr_poll_state.due_ms,excluded.due_ms)",
            [due],
        )
        .map_err(|_| stale())?;
    Ok(())
}

pub(super) struct Credential {
    pub token: Option<Zeroizing<String>>,
    pub proof: Option<[u8; 32]>,
}

fn credential_error() -> OrchestrationError {
    OrchestrationError::new(
        ErrorCode::ScopeDenied,
        false,
        "orch.error.prCredentialUnavailable",
    )
}

impl Credential {
    fn parse(reference: &str, token: Zeroizing<String>) -> Result<Self> {
        if !reference.starts_with("vault:")
            || !(7..=256).contains(&reference.len())
            || !(1..=4096).contains(&token.len())
            || !token.bytes().all(|b| b.is_ascii_graphic())
        {
            return Err(credential_error());
        }
        let mut hasher = Sha256::new();
        hasher.update(reference.as_bytes());
        hasher.update([0]);
        hasher.update(token.as_bytes());
        Ok(Self {
            token: Some(token),
            proof: Some(hasher.finalize().into()),
        })
    }

    pub(super) fn resolve(owner: &OrchestrationService) -> Result<Self> {
        match std::env::var("TAOMNI_GITHUB_TOKEN_REF") {
            Ok(reference) if reference.starts_with("vault:") => {
                let token = owner
                    .live_reads
                    .as_ref()
                    .and_then(|h| h.vault.upgrade())
                    .and_then(|v| {
                        v.resolve_for_kind(&reference, "github-pr-watch")
                            .ok()
                            .flatten()
                    })
                    .ok_or_else(credential_error)?;
                Self::parse(&reference, token)
            }
            Err(std::env::VarError::NotPresent) => Ok(Self {
                token: None,
                proof: None,
            }),
            _ => Err(credential_error()),
        }
    }

    pub(super) fn check(&self, review: &Binding) -> Result<()> {
        if self.proof != review.auth {
            return Err(credential_error());
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn test_sample(reference: &str, token: &str) -> Result<Self> {
        Self::parse(reference, Zeroizing::new(token.into()))
    }
}
