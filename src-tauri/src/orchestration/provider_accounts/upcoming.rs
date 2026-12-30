//! Inspect future signatures for scheduling only. Read each slot once per
//! scan and join it only at the authenticated end of the preceding period.
//! No future window is ever returned in the usable login list.
use super::*;
use crate::orchestration::provider_home::future_login;
use series::{MAX_WINDOWS, WindowRef};
use std::collections::BTreeMap;

struct Window {
    row: WindowRef,
    proof: SignedLogin,
}

#[derive(Default)]
pub(super) struct Candidates {
    first: Vec<Window>,
    following: Vec<Window>,
}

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
        let mut choices = Self::scan(store, profile, current, rejected, now, || {
            if service.vault_epoch() != epoch || service.is_vault_locked() {
                return Err(invalid());
            }
            Ok(())
        })?;
        if !rotation.is_null() {
            if let Some(group) = rotation.get("series") {
                let reviewed = group["windows"].as_array().ok_or_else(invalid)?;
                if choices.agrees(reviewed) {
                    choices.following.truncate(reviewed.len() - 1);
                    rotation["series"]["verified"] = json!(true);
                } else {
                    choices.following.clear();
                }
            } else {
                choices.following.clear();
            }
            choices.first.retain(|w| {
                rotation["slotRef"] == w.row.slot_ref
                    && rotation["atMs"] == w.row.starts_at_ms
                    && rotation["credentialGeneration"] == w.row.credential_generation
            });
            if let [next] = choices.first.as_slice() {
                rotation["nextWindow"] = json!(next.row);
            }
        }
        if !choices.first.is_empty() && now_ms() >= current.expires {
            return Err(invalid());
        }
        Ok(choices)
    }

    pub(super) fn scan(
        store: &OrchestrationStore,
        profile: &Path,
        current: &SignedLogin,
        slots: &[Option<String>],
        now: i64,
        check: impl Fn() -> Result<()>,
    ) -> Result<Self> {
        let mut by_start = BTreeMap::new();
        for slot in slots.iter().flatten() {
            check()?;
            let Ok((start, proof)) = future_login(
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
            let generation = proof.login.identity.generation;
            let row = WindowRef::new(store.generation(), &proof, start);
            // Same-generation aliases for one date cannot be told apart
            // safely. Keep that ambiguity even after a third occurrence.
            by_start
                .entry(start)
                .or_insert_with(BTreeMap::new)
                .entry(generation)
                .and_modify(|item| *item = None)
                .or_insert(Some(Window { row, proof }));
        }
        check()?;
        let initial = by_start.remove(&current.expires).unwrap_or_default();
        let unique = initial.len() == 1;
        let first: Vec<_> = initial.into_values().flatten().collect();
        let mut result = Self {
            first,
            following: Vec::new(),
        };
        if !unique || result.first.len() != 1 {
            return Ok(result);
        }
        while result.following.len() + 1 < MAX_WINDOWS {
            let Some(last) = result.following.last().or_else(|| result.first.first()) else {
                break;
            };
            let Some(peers) = by_start.remove(&last.proof.expires) else {
                break;
            };
            if peers.len() != 1 {
                break;
            }
            let Some(Some(next)) = peers.into_values().next() else {
                break;
            };
            if !result
                .first
                .iter()
                .chain(&result.following)
                .all(|prev| rotation::eligible(&prev.proof, &next.proof))
            {
                break;
            }
            result.following.push(next);
        }
        Ok(result)
    }

    fn ordered(&self) -> impl Iterator<Item = &Window> {
        self.first.iter().chain(&self.following)
    }

    fn agrees(&self, rows: &[Value]) -> bool {
        self.first.len() == 1
            && !rows.is_empty()
            && rows.len() <= self.count()
            && self
                .ordered()
                .zip(rows)
                .all(|(item, row)| json!(item.row) == *row)
    }

    pub(super) fn reviewed(&self, rows: &[WindowRef]) -> Result<Vec<&SignedLogin>> {
        if self.first.len() != 1 || rows.is_empty() || rows.len() > self.count() {
            return Err(invalid());
        }
        self.ordered()
            .zip(rows)
            .map(|(item, row)| {
                if &item.row != row {
                    return Err(invalid());
                }
                Ok(&item.proof)
            })
            .collect()
    }

    pub(super) fn propose(&self, rotation: &Value) -> Option<Vec<&WindowRef>> {
        (rotation.is_null() && !self.following.is_empty())
            .then(|| self.ordered().map(|w| &w.row).collect())
    }

    pub(super) fn project(&self, rotation: &Value) -> Vec<Value> {
        if rotation.is_null() {
            self.first.iter().map(|w| json!(w.row)).collect()
        } else {
            Vec::new()
        }
    }

    pub(super) fn count(&self) -> usize {
        self.first.len() + self.following.len()
    }

    pub(super) fn exact(&self, slot: &str, starts: i64, expires: i64) -> Result<&SignedLogin> {
        self.first
            .iter()
            .find(|w| {
                w.row.slot_ref == slot
                    && w.row.starts_at_ms == starts
                    && w.row.expires_at_ms == expires
            })
            .map(|w| &w.proof)
            .ok_or_else(invalid)
    }
}
