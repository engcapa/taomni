//! A single package, two explicitly selected visible sheets and one
//! identical A1 rectangle. Only coordinate and change class may leave
//! the owner window. No cell value is kept in a pending comparison.
use super::*;
use crate::viewer::workbook_projection::{Cell, Kind};
use serde::Serialize;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[derive(Serialize, PartialEq, Eq, Copy, Clone)]
#[serde(rename_all = "camelCase")]
enum Change {
    Same,
    Added,
    Removed,
    TypeChanged,
    ValueChanged,
}

#[derive(Serialize, PartialEq, Eq)]
struct Difference {
    address: String,
    change: Change,
}

fn compare(left: &Cell, right: &Cell) -> Result<Difference> {
    if left.address != right.address {
        return Err(denied());
    }
    let change = match (left.kind, right.kind) {
        (Kind::Blank, Kind::Blank) => Change::Same,
        (Kind::Blank, _) => Change::Added,
        (_, Kind::Blank) => Change::Removed,
        (a, b) if a != b => Change::TypeChanged,
        _ if left.value != right.value => Change::ValueChanged,
        _ => Change::Same,
    };
    Ok(Difference {
        address: left.address.clone(),
        change,
    })
}

#[derive(Serialize, PartialEq, Eq)]
pub(super) struct Comparison {
    baseline: u32,
    candidate: u32,
    range: String,
    differences: Vec<Difference>,
    displayed: [u8; 32],
}

impl Comparison {
    // Bind both typed input rows and the complete, redacted recipient
    // projection to the original owner, task and exact proposal.
    pub(super) fn calculate(
        p: &Pending,
        id: &str,
        expires: i64,
        left: &Rectangle,
        right: &Rectangle,
    ) -> Result<Self> {
        if p.access.scope != Scope::WorkbookDifferences
            || left.sheet.index == right.sheet.index
            || left.range != right.range
            || !(1..=64).contains(&left.cells.len())
            || left.cells.len() != right.cells.len()
        {
            return Err(denied());
        }
        let differences = left
            .cells
            .iter()
            .zip(&right.cells)
            .map(|(a, b)| compare(a, b))
            .collect::<Result<Vec<_>>>()?;
        let rows = left
            .cells
            .iter()
            .zip(&right.cells)
            .zip(&differences)
            .map(|((a, b), v)| (&a.address, a.kind, &a.value, b.kind, &b.value, v.change))
            .collect::<Vec<_>>();
        let file = p.selection.get().ok_or_else(denied)?.details();
        let a = &p.access;
        let raw = Zeroizing::new(
            serde_json::to_vec(&(
                "public-workbook-differences-v1",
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
                (&file["name"], &file["digest"], &file["bytes"]),
                (left.sheet.index, &left.sheet.name),
                (right.sheet.index, &right.sheet.name),
                &left.range,
                rows,
            ))
            .map_err(|_| denied())?,
        );
        Ok(Self {
            baseline: left.sheet.index,
            candidate: right.sheet.index,
            range: left.range.clone(),
            differences,
            displayed: Sha256::digest(raw.as_slice()).into(),
        })
    }

    pub(super) fn review(
        &self,
        p: &Pending,
        proposal: &str,
        expires: i64,
        left: &Rectangle,
        right: &Rectangle,
    ) -> Result<Value> {
        let file = p.selection.get().ok_or_else(denied)?;
        Ok(
            json!({"status":"comparison","review":p.id,"proposal":proposal,"expiresAtMs":expires,
            "agentId":p.access.agent,"runId":p.access.run,"file":file.details(),"range":self.range,
            "baseline":left.sheet,"candidate":right.sheet,"before":left.cells,"after":right.cells,
            "differences":self.differences}),
        )
    }

    pub(super) fn accepts(&self, visible: &str) -> bool {
        visible == hex::encode(self.displayed)
    }

    pub(super) fn commitment(&self, p: &Pending, salt: &[u8; 16]) -> Result<[u8; 32]> {
        let a = &p.access;
        let offer = p.offer.get().ok_or_else(denied)?;
        if a.scope != Scope::WorkbookDifferences
            || self.baseline == self.candidate
            || !matches!(&offer.projection, Preview::Compared(_))
        {
            return Err(denied());
        }
        let bytes = Zeroizing::new(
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
                self,
            ))
            .map_err(|_| denied())?,
        );
        let mut digest = Sha256::new();
        digest.update(b"taomni.workbook-differences.v1\0");
        digest.update(salt);
        digest.update(bytes.as_slice());
        Ok(digest.finalize().into())
    }

    pub(super) fn reproject(&self, p: &Pending, live: &dyn Fn() -> bool) -> Result<()> {
        let file = p.selection.get().ok_or_else(denied)?;
        let offer = p.offer.get().ok_or_else(denied)?;
        let (left, right) = file.pair(self.baseline, self.candidate, self.range.clone(), live)?;
        let observed = Self::calculate(p, &offer.id, offer.expires, &left, &right)?;
        if observed != *self || !live() || !offer.live() {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn response(&self, id: &str) -> Value {
        json!({"action":CELL_DIFFERENCES,"operationId":id,"range":self.range,"differences":self.differences})
    }
}
