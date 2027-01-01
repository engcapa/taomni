//! A longer history uses two bounded snapshots. Do the expensive signature
//! work between them, without retaining a store guard or a Vault lease.
use super::*;
use crate::orchestration::billing_identity::authority_version;

const LIMIT: usize = PAGE_SIZE * 8;

fn capture(store: &OrchestrationStore, cursor: &Cursor) -> Result<Vec<Fact>, OrchestrationError> {
    let (_, offset) = position(store, Some(cursor))?;
    let start = offset as usize;
    if !(MAX_REVIEW_ROWS..LIMIT).contains(&start) {
        return Err(invalid());
    }
    let end = start + PAGE_SIZE;
    let rows = select_facts(store, 0, end)?;
    if rows.len() <= start || rows.len() > end {
        return Err(invalid());
    }
    Ok(rows)
}

// Never acquire the authority gate under the store guard. A lock/unlock
// while waiting for the database invalidates even a currently unlocked read.
fn require_epoch(service: &OrchestrationService, epoch: u64) -> Result<(), OrchestrationError> {
    if service.is_vault_locked() || service.vault_epoch() != epoch {
        return Err(invalid());
    }
    Ok(())
}

pub(in crate::orchestration::billing_receipts) struct Extended<'a> {
    service: &'a OrchestrationService,
    generation: String,
    epoch: u64,
    issuers: [u8; 32],
    cursor: Cursor,
    facts: Vec<Fact>,
    statements: Vec<Statement>,
}

impl<'a> Extended<'a> {
    pub(in crate::orchestration::billing_receipts) fn prepare(
        service: &'a OrchestrationService,
        epoch: u64,
        generation: &str,
        cursor: Cursor,
    ) -> Result<Self, OrchestrationError> {
        if !service.is_primary_writer() || generation != service.generation() {
            return Err(invalid());
        }
        drop(service.authority_guard(COMMAND, epoch)?);
        let issuers = authority_version();
        let facts = {
            let store = service.store_guard()?;
            require_epoch(service, epoch)?;
            if generation != store.generation() {
                return Err(invalid());
            }
            let snapshot = store.conn.unchecked_transaction().map_err(|_| invalid())?;
            let facts = capture(&store, &cursor)?;
            snapshot.commit().map_err(|_| invalid())?;
            facts
        };
        let mut statements = Vec::with_capacity(facts.len());
        for chunk in facts.chunks(PAGE_SIZE) {
            drop(service.authority_guard(COMMAND, epoch)?);
            for row in chunk {
                require_epoch(service, epoch)?;
                statements.push(authenticate::<Statement>(&row.raw)?);
            }
        }
        Ok(Self {
            service,
            generation: generation.to_owned(),
            epoch,
            issuers,
            cursor,
            facts,
            statements,
        })
    }

    pub(in crate::orchestration::billing_receipts) fn publish(
        self,
    ) -> Result<Value, OrchestrationError> {
        drop(self.service.authority_guard(COMMAND, self.epoch)?);
        let items = {
            let store = self.service.store_guard()?;
            require_epoch(self.service, self.epoch)?;
            if self.generation != store.generation() {
                return Err(invalid());
            }
            let snapshot = store.conn.unchecked_transaction().map_err(|_| invalid())?;
            // Compare the whole ordered input including raw bytes and receipt
            // times. A stable watermark alone cannot detect an in-place edit.
            if capture(&store, &self.cursor)? != self.facts {
                return Err(invalid());
            }
            let items = self
                .facts
                .iter()
                .zip(&self.statements)
                .map(|(fact, bill)| {
                    require_epoch(self.service, self.epoch)?;
                    project_exact(&store, fact, bill)
                })
                .collect::<Result<Vec<_>, _>>()?;
            snapshot.commit().map_err(|_| invalid())?;
            items
        };
        let _guard = self.service.authority_guard(COMMAND, self.epoch)?;
        if !self.service.is_primary_writer()
            || self.generation != self.service.generation()
            || self.issuers != authority_version()
        {
            return Err(invalid());
        }
        Ok(
            json!({"review":"settlementExtendedV1", "generation":self.generation,
            "end":self.cursor, "items":items}),
        )
    }
}

// The captured envelope has already been authenticated and is still the
// latest revision. Require its matching fenced charge in this same snapshot.
// No legacy receipt or renderer claim can supply a missing statement.
fn project_exact(
    store: &OrchestrationStore,
    fact: &Fact,
    bill: &Statement,
) -> Result<Value, OrchestrationError> {
    let (_, net) = bill.validate(store, fact.received)?;
    if bill.profile_generation != store.generation()
        || bill.revision != fact.revision
        || bill.dispatch_id != fact.dispatch
        || bill.reservation_turn_id != fact.turn
    {
        return Err(invalid());
    }
    let matches: bool = store
        .conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM fenced_turn_final_costs
            WHERE dispatch_id=?1 AND reservation_turn_id=?2 AND amount_nano=?3
            AND revision=?4 AND receipt_id=?5 AND provider_instance=?6
            AND native_session_ref=?7 AND native_turn_id=?8)",
            params![
                fact.dispatch,
                fact.turn,
                net.to_string(),
                bill.revision,
                bill.receipt_id,
                bill.identity.provider,
                bill.native_session,
                bill.native_turn
            ],
            |row| row.get(0),
        )
        .map_err(|_| invalid())?;
    if !matches {
        return Err(invalid());
    }
    render(store, fact, bill, net, Some(Review::SettlementExtended))
}
