//! Prepared intents cannot start Git until the worker owns the durable CAS.
use super::*;

struct JobGuard {
    runtime: Arc<super::super::MobileRuntime>,
    nonce: String,
}
impl Drop for JobGuard {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.runtime.clone_jobs.0.lock() {
            jobs.remove(&self.nonce);
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn schedule(
    s: &Service,
    binding: Binding,
    source: String,
    proxy: Option<String>,
    token: CancellationToken,
    deadline: Instant,
    mut receipt: Receipt,
    id: String,
) {
    let guard = JobGuard {
        runtime: s.runtime.clone(),
        nonce: receipt.nonce.clone(),
    };
    let s = s.clone();
    tokio::task::spawn_blocking(move || {
        let _guard = guard;
        let service = s.core.state().core.orchestration.service();
        let owned=service.commit_admitted(COMMAND,binding.vault_epoch,|store|{
            let n=store.conn.execute(
                "UPDATE idempotency_keys SET receipt_json=json_set(receipt_json,'$.status','running')
                 WHERE generation=?1 AND principal_id=?2 AND command=?3 AND request_id=?4
                 AND entity_ref=?5 AND state='in_flight' AND json_extract(receipt_json,'$.nonce')=?6
                 AND json_extract(receipt_json,'$.status')='prepared'",
                params![binding.generation,binding.owner,COMMAND,id,binding.target_hash,receipt.nonce]
            ).map_err(|e|store_err("start mobile clone",e))?;
            if n!=1{return Err(receipt_error());}
            Ok(())
        });
        if owned.is_ok() {
            receipt.status = "running".into();
            run_clone(
                &s,
                &binding,
                &source,
                proxy.as_deref(),
                &token,
                deadline,
                &mut receipt,
            );
        } else {
            receipt.terminal("cancelled", Some("clone_revoked"), false);
        }
        if store_terminal(&s, &binding, &id, &receipt).is_err() {
            tracing::warn!("Mobile clone terminal receipt unavailable; retain durable intent");
        }
    });
}
