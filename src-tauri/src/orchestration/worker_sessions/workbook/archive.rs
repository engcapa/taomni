//! The owner saw the entire verified inventory and chose a strict ordered
//! subset. The Worker never sees a local filename, an unselected member,
//! a CRC, a selection index, a review digest or an extracted byte.
use super::*;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[derive(PartialEq, Eq)]
pub(super) struct Approval {
    indices: Vec<u32>,
    displayed: [u8; 32],
}

impl Approval {
    pub(super) fn new(p: &Pending, id: &str, expires: i64, indices: &[u32]) -> Result<Self> {
        if p.access.scope != Scope::ArchiveMembers || p.selection.get().is_some() {
            return Err(denied());
        }
        let file = p.archive.get().ok_or_else(denied)?;
        let rows = file.selected(indices)?;
        let a = &p.access;
        let bytes = Zeroizing::new(
            serde_json::to_vec(&(
                "taomni.public-archive.review.v1",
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
                file.binding(),
                indices,
                rows,
            ))
            .map_err(|_| denied())?,
        );
        Ok(Self {
            indices: indices.to_vec(),
            displayed: Sha256::digest(bytes.as_slice()).into(),
        })
    }

    pub(super) fn accepts(&self, displayed: &str) -> bool {
        displayed == hex::encode(self.displayed)
    }

    fn entries(&self, p: &Pending) -> Result<Vec<Value>> {
        let file = p.archive.get().ok_or_else(denied)?;
        Ok(file
            .selected(&self.indices)?
            .into_iter()
            .map(|(path, bytes)| json!({"path":path,"bytes":bytes}))
            .collect())
    }

    pub(super) fn review(&self, p: &Pending, id: &str, expires: i64) -> Result<Value> {
        let file = p.archive.get().ok_or_else(denied)?;
        Ok(
            json!({"status":"archiveReview","review":p.id,"proposal":id,"expiresAtMs":expires,
            "agentId":p.access.agent,"runId":p.access.run,"file":file.details(),
            "memberNumbers":self.indices,"entries":self.entries(p)?}),
        )
    }

    fn current(&self, p: &Pending) -> Result<()> {
        let offer = p.offer.get().ok_or_else(denied)?;
        if !matches!(&offer.projection, Preview::ArchiveMembers(v) if v == self)
            || !p.live()
            || !offer.live()
            || *self != Self::new(p, &offer.id, offer.expires, &self.indices)?
        {
            return Err(denied());
        }
        Ok(())
    }

    pub(super) fn commitment(&self, p: &Pending, salt: &[u8; 16]) -> Result<[u8; 32]> {
        self.current(p)?;
        let a = &p.access;
        let binding = Zeroizing::new(
            serde_json::to_vec(&(
                a.epoch,
                a.vault,
                a.deadline,
                a.scope.action(),
                &p.id,
                &p.subscription,
            ))
            .map_err(|_| denied())?,
        );
        let mut hash = Sha256::new();
        hash.update(b"taomni.public-archive.claim.v1\0");
        hash.update(salt);
        hash.update(binding.as_slice());
        hash.update(self.displayed);
        Ok(hash.finalize().into())
    }

    pub(super) fn verify(&self, p: &Pending, live: &dyn Fn() -> bool) -> Result<()> {
        self.current(p)?;
        let file = p.archive.get().ok_or_else(denied)?;
        file.verify(live)?;
        self.current(p)
    }

    pub(super) fn response(&self, p: &Pending, id: &str) -> Result<Value> {
        self.current(p)?;
        p.archive.get().ok_or_else(denied)?.unchanged()?;
        Ok(json!({"operationId":id,"action":ARCHIVE_MEMBERS,"entries":self.entries(p)?}))
    }
}
