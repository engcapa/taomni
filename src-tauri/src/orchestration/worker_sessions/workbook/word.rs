//! One user-selected, visibly reviewed rectangle. Retain only the display
//! proof until the worker reads the original file independently.
use super::*;
use crate::viewer::workbook_projection::{Cell, word::Table};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[derive(PartialEq, Eq)]
pub(super) struct Approval {
    table: Table,
    range: String,
    displayed: [u8; 32],
}

impl Approval {
    pub(super) fn new(
        p: &Pending,
        id: &str,
        expires: i64,
        table: Table,
        range: String,
        cells: &[Cell],
    ) -> Result<Self> {
        if p.access.scope != Scope::WordTable || !(1..=64).contains(&cells.len()) {
            return Err(denied());
        }
        let source = p.selection.get().ok_or_else(denied)?;
        let details = source.details();
        let tables = details["tables"].as_array().ok_or_else(denied)?;
        if tables.get(table.index.checked_sub(1).ok_or_else(denied)? as usize)
            != Some(&json!(table))
        {
            return Err(denied());
        }
        let tables = tables
            .iter()
            .map(|v| (&v["index"], &v["rows"], &v["columns"]))
            .collect::<Vec<_>>();
        let rows = cells
            .iter()
            .map(|c| (&c.address, c.kind, &c.value))
            .collect::<Vec<_>>();
        let a = &p.access;
        let payload = Zeroizing::new(
            serde_json::to_vec(&(
                "taomni.public-word-table.review.v1",
                (
                    &a.generation,
                    &a.run,
                    &a.task,
                    &a.dispatch,
                    &a.agent,
                    &p.subscription,
                    p.context(),
                    &p.id,
                    id,
                    expires,
                ),
                (
                    &details["name"],
                    &details["digest"],
                    &details["bytes"],
                    tables,
                ),
                (table.index, table.rows, table.columns),
                &range,
                rows,
            ))
            .map_err(|_| denied())?,
        );
        Ok(Self {
            table,
            range,
            displayed: Sha256::digest(payload.as_slice()).into(),
        })
    }

    pub(super) fn review(
        &self,
        p: &Pending,
        id: &str,
        expires: i64,
        cells: &[Cell],
    ) -> Result<Value> {
        let file = p.selection.get().ok_or_else(denied)?;
        Ok(
            json!({"status":"tableReview","review":p.id,"proposal":id,"expiresAtMs":expires,
            "agentId":p.access.agent,"runId":p.access.run,"file":file.details(),
            "table":self.table,"range":self.range,"cells":cells}),
        )
    }

    pub(super) fn accepts(&self, visible: &str) -> bool {
        visible == hex::encode(self.displayed)
    }

    pub(super) fn commitment(&self, p: &Pending, salt: &[u8; 16]) -> Result<[u8; 32]> {
        let offer = p.offer.get().ok_or_else(denied)?;
        if !matches!(&offer.projection, Preview::WordTable(proof) if proof == self)
            || p.access.scope != Scope::WordTable
        {
            return Err(denied());
        }
        let a = &p.access;
        let binding = Zeroizing::new(
            serde_json::to_vec(&(
                &a.generation,
                &a.run,
                &a.task,
                &a.dispatch,
                a.epoch,
                a.vault,
                &a.agent,
                a.deadline,
                a.scope.action(),
                &p.id,
                &offer.id,
                offer.expires,
            ))
            .map_err(|_| denied())?,
        );
        let mut hash = Sha256::new();
        hash.update(b"taomni.public-word-table.claim.v1\0");
        hash.update(salt);
        hash.update(binding.as_slice());
        hash.update(self.displayed);
        Ok(hash.finalize().into())
    }

    fn verify_cells(&self, p: &Pending, table: Table, cells: &[Cell]) -> Result<()> {
        let offer = p.offer.get().ok_or_else(denied)?;
        if table != self.table
            || !p.live()
            || !offer.live()
            || *self
                != Self::new(
                    p,
                    &offer.id,
                    offer.expires,
                    table,
                    self.range.clone(),
                    cells,
                )?
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn read(&self, p: &Pending, live: &dyn Fn() -> bool) -> Result<Vec<Cell>> {
        let file = p.selection.get().ok_or_else(denied)?;
        let (table, cells) = file.table(self.table.index, &self.range, live)?;
        self.verify_cells(p, table, &cells)?;
        if !live() {
            return Err(denied());
        }
        Ok(cells)
    }

    pub(super) fn response(&self, p: &Pending, id: &str, cells: &[Cell]) -> Result<Value> {
        self.verify_cells(p, self.table, cells)?;
        // No file name, path, hash, table ordinal, other ranges or review
        // identifiers leave the original owner. The cells are inert text.
        Ok(json!({"action":WORD_TABLE,"operationId":id,"range":self.range,"cells":cells}))
    }
}
