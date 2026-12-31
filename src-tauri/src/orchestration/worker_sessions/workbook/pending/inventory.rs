//! Public archive selection remains bound to the same chooser and owner.
//! Only the desktop sees a complete list before choosing the subset.
use super::*;

impl Pending {
    pub(super) fn choose_archive(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        root: &std::path::Path,
        path: PathBuf,
    ) -> Result<Value> {
        let zip = PublicArchive::choose(root, path, self.access.vault, &|| self.live())?;
        let details = zip.details();
        self.publish(owner, false, || {
            zip.unchanged()?;
            self.archive.set(zip).map_err(|_| denied())?;
            Ok(json!({"status":"chosen","review":self.id,"expiresAtMs":self.expires,"file":details}))
        })
    }

    pub(in crate::orchestration::worker_sessions::workbook) fn review_archive(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        member_numbers: Vec<u32>,
    ) -> Result<Value> {
        if self.access.scope != Scope::ArchiveMembers || self.offer.get().is_some() {
            return Err(denied());
        }
        self.publish(owner, false, || Ok(()))?;
        let file = self.archive.get().ok_or_else(denied)?;
        let id = fresh();
        let expires = self.expires.min(now_ms() + PREVIEW.as_millis() as i64);
        let until = self.limit.min(Instant::now() + PREVIEW);
        let proof = archive::Approval::new(self, &id, expires, &member_numbers)?;
        file.verify(&|| self.live())?;
        let answer = proof.review(self, &id, expires)?;
        let offer = Offer {
            id,
            expires,
            until,
            projection: Preview::ArchiveMembers(proof),
        };
        self.publish(owner, false, || {
            file.unchanged()?;
            if !offer.live() {
                return Err(denied());
            }
            self.offer.set(offer).map_err(|_| denied())?;
            Ok(answer)
        })
    }

    pub(super) fn check_archive(
        self: &Arc<Self>,
        owner: &OrchestrationService,
        id: Option<&str>,
    ) -> Result<Value> {
        let file = self.archive.get().ok_or_else(denied)?;
        file.recheck(&|| self.live())?;
        self.publish(owner, false, || {
            file.unchanged()?;
            Ok(json!({"status":"current","review":self.id,"proposal":id,
            "expiresAtMs":self.offer.get().map_or(self.expires,|p|p.expires)}))
        })
    }
}
