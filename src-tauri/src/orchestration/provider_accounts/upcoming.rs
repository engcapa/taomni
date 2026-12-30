//! Scheduling-only review of provisioned credentials whose signed beginning
//! equals the selected account's signed end. These rows never enter the list
//! of usable logins. The normal supervisor still requires a live proof when
//! the switch actually becomes due.
use super::*;
use crate::orchestration::provider_home::next_login;
use std::collections::BTreeMap;

struct Window {
    reference: String,
    start: i64,
    proof: SignedLogin,
}

impl Window {
    fn project(&self) -> Value {
        json!({
            "slotRef":self.reference,
            "startsAtMs":self.start,
            "expiresAtMs":self.proof.expires,
            "credentialGeneration":self.proof.login.identity.generation.to_string(),
        })
    }
}

#[derive(Default)]
pub(super) struct Candidates(Vec<Window>);

impl Candidates {
    pub(super) fn inspect(
        service: &OrchestrationService,
        store: &OrchestrationStore,
        epoch: u64,
        profile: &Path,
        current: Option<&SignedLogin>,
        rejected: &[Option<String>],
        now: i64,
        rotation: &mut Value,
    ) -> Result<Self> {
        let Some(current) = current else {
            return Ok(Self::default());
        };
        if current.expires <= now || rotation["available"] == true {
            return Ok(Self::default());
        }
        let mut by_generation = BTreeMap::new();
        for slot in rejected.iter().flatten() {
            if service.vault_epoch() != epoch || service.is_vault_locked() {
                return Err(invalid());
            }
            let Ok(proof) = next_login(
                profile,
                &current.login.identity.provider,
                slot,
                now,
                current.expires,
            ) else {
                continue;
            };
            if !rotation::eligible(current, &proof) || admissible(store, &proof).is_err() {
                continue;
            }
            // Ambiguous future revisions cannot be distinguished by a
            // renderer alias. Refuse the entire revision, independent of order.
            let generation = proof.login.identity.generation;
            let reference = rotation::reference(store.generation(), &proof.login);
            by_generation
                .entry(generation)
                .and_modify(|row| *row = None)
                .or_insert(Some(Window {
                    reference,
                    start: current.expires,
                    proof,
                }));
        }
        let mut rows: Vec<_> = by_generation.into_values().flatten().collect();
        if !rotation.is_null() {
            rows.retain(|w| {
                rotation["slotRef"] == w.reference
                    && rotation["atMs"] == w.start
                    && rotation["credentialGeneration"]
                        == w.proof.login.identity.generation.to_string()
            });
            if let [next] = rows.as_slice() {
                rotation["nextWindow"] = next.project();
            }
        }
        if !rows.is_empty() && now_ms() >= current.expires {
            return Err(invalid());
        }
        Ok(Self(rows))
    }

    pub(super) fn project(&self, rotation: &Value) -> Vec<Value> {
        if rotation.is_null() {
            self.0.iter().map(Window::project).collect()
        } else {
            Vec::new()
        }
    }

    pub(super) fn count(&self) -> usize {
        self.0.len()
    }

    pub(super) fn exact(&self, slot: &str, starts: i64, expires: i64) -> Result<&SignedLogin> {
        self.0
            .iter()
            .find(|row| {
                row.reference == slot && row.start == starts && row.proof.expires == expires
            })
            .map(|w| &w.proof)
            .ok_or_else(invalid)
    }
}
