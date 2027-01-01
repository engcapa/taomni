//! Real store, plan, Vault and request handling. Network exchanges are
//! hosted separately. Local tests inject only the typed driver outcome.
use super::*;

impl Fixture {
    fn remote_request(&self, cmd: Value) -> Result<Value> {
        self.request(cmd)
            .apply_for(&self.owner, self.owner.vault_epoch(), REMOTE)
    }

    fn remote_review(&self) -> Result<Value> {
        let list = self.remote_request(json!({"type":"list"}))?;
        let target = &list["targets"][0];
        self.remote_request(
            json!({"type":"review","targetRef":target["targetRef"],"route":{"mode":"direct"}}),
        )
    }

    fn remote_cached(&self, token: &str) -> Arc<Review> {
        self.owner
            .worker_sessions
            .take_for(
                self.dispatch(),
                &self.task,
                token,
                self.owner.vault_epoch(),
                REMOTE,
            )
            .unwrap()
    }

    fn remote_operation(&self) -> Arc<Operation> {
        let review = self.remote_review().unwrap();
        let op = Operation::new(self.remote_cached(review["review"].as_str().unwrap())).unwrap();
        op.start(&self.owner).unwrap();
        op
    }
}

fn remote(sftp: bool) -> Fixture {
    let row = ssh::tests::entry(sftp);
    ssh::CATALOG.set(Some(json!([row]).to_string()));
    Fixture::setup(row, "synthetic-db-value")
}

#[tokio::test]
async fn r178_ssh_and_sftp_require_their_own_endpoint_current_lease_and_opaque_receipt() {
    for sftp in [false, true] {
        let f = remote(sftp);
        let action = if sftp { SFTP_VERIFY } else { REVISION };
        let other = if sftp { REVISION } else { SFTP_VERIFY };
        assert!(f.command(json!({"type":"list"})).is_err());
        assert!(
            f.request(json!({"type":"list"}))
                .apply_for(&f.owner, f.owner.vault_epoch(), workspace::COMMAND)
                .is_err()
        );
        let review = f.remote_review().unwrap();
        assert_eq!(review["hostChanged"], false);
        redacted(&review);
        assert!(
            f.command(json!({"type":"start","review":review["review"],"confirmed":true}))
                .is_err()
        );
        let op = Operation::new(f.remote_cached(review["review"].as_str().unwrap())).unwrap();
        op.start(&f.owner).unwrap();
        let credential = op.approval.remote().unwrap().source.credential().unwrap();
        assert_eq!(credential.as_str(), "synthetic-db-value");
        assert!(op.publish(Projection::Flag(true)).is_err());
        let scope = if sftp {
            Scope::SftpVerify
        } else {
            Scope::SshRevision
        };
        op.publish(ssh::comparison::projection(&op.approval, scope, !sftp).unwrap())
            .unwrap();
        let read = json!({"action":action,"operationId":op.id});
        for invalid in [
            json!({"action":other,"operationId":op.id}),
            json!({"action":action,"operationId":op.id,"path":"other"}),
            json!({"action":action,"operationId":op.id,"command":"echo"}),
            json!({"action":action,"operationId":op.id,"host":"localhost"}),
        ] {
            assert!(!f.invoke(invalid).ok);
        }
        let result = f.invoke(read.clone()).result.unwrap();
        redacted(&result);
        assert_eq!(result["matches"], !sftp);
        assert_eq!(result.get("exitCode").is_some(), !sftp);
        assert_eq!(result.as_object().unwrap().len(), if sftp { 3 } else { 4 });
        assert!(!f.invoke(read).ok);
        assert_eq!(
            f.remote_request(json!({"type":"history"})).unwrap()["items"][0]["state"],
            "consumed"
        );
        assert_eq!(f.history(), json!([]));
        let s = f.owner.store_guard().unwrap();
        assert!(matches!(
            route::Choice::saved(&s).unwrap(),
            route::Choice::Settings {}
        ));
        assert!(matches!(
            route::Choice::saved_for(&s, REMOTE).unwrap(),
            route::Choice::Direct {}
        ));
    }
}

#[tokio::test]
async fn r178_mismatched_host_invalidates_ready_data_and_all_old_reviews_across_acknowledgement() {
    let f = remote(false);
    let active = f.remote_operation();
    active
        .publish(ssh::comparison::projection(&active.approval, Scope::SshRevision, true).unwrap())
        .unwrap();
    let earlier = f.remote_review().unwrap();
    let earlier = f.remote_cached(earlier["review"].as_str().unwrap());
    ssh::tests::present_other_key(&active.approval).await;
    assert!(active.ensure_current().is_err());
    assert!(
        !f.invoke(json!({"action":REVISION,"operationId":active.id}))
            .ok
    );
    active.finish("revoked");
    assert!(earlier.check().is_err());
    let again = f.remote_review().unwrap();
    assert_eq!(again["hostChanged"], true);
    // Missing or crossed acknowledgements consume a stale challenge without
    // reaching the network.
    assert!(
        f.remote_request(json!({"type":"start","review":again["review"],"confirmed":true}))
            .is_err()
    );
    assert!(
        f.remote_request(
            json!({"type":"start","review":again["review"],"confirmed":true,
        "acknowledgeHostChange":true})
        )
        .is_err()
    );
    let fresh = f.remote_operation();
    assert!(fresh.approval.resource.trust().unwrap().blocked());
    fresh
        .publish(ssh::comparison::projection(&fresh.approval, Scope::SshRevision, false).unwrap())
        .unwrap();
    assert!(earlier.check().is_err());
    assert_eq!(f.remote_review().unwrap()["hostChanged"], false);
    assert!(
        f.invoke(json!({"action":REVISION,"operationId":fresh.id}))
            .ok
    );
}

#[tokio::test]
async fn r178_remote_rejects_changed_configuration_cross_kind_credentials_and_cancelled_operations()
{
    let f = remote(true);
    let op = f.remote_operation();
    assert!(matches!(
        engine::read(op.approval.clone(), {
            let stop = CancellationToken::new();
            stop.cancel();
            stop
        })
        .await,
        Err(Failure::Cancelled)
    ));
    assert!(
        f.command(json!({"type":"cancel","operationId":op.id}))
            .is_err()
    );
    f.remote_request(json!({"type":"cancel","operationId":op.id}))
        .unwrap();
    assert!(
        op.publish(op.sample_comparison(Scope::SftpVerify, true))
            .is_err()
    );
    op.finish("unconfirmed");
    let next = f.remote_operation();
    let mut new = ssh::tests::entry(true);
    new["ssh"]["fileName"] = json!("replacement.bin");
    ssh::CATALOG.set(Some(json!([new]).to_string()));
    assert!(next.ensure_current().is_err());
    next.finish("revoked");
    let f = remote(false);
    f.vault
        .put_fixed(
            CREDENTIAL,
            "db-password",
            "wrong kind",
            "synthetic-db-value",
        )
        .unwrap();
    let review = f.remote_review().unwrap();
    assert!(
        f.remote_cached(review["review"].as_str().unwrap())
            .remote()
            .unwrap()
            .source
            .credential()
            .is_err()
    );
    f.db.execute("UPDATE sessions SET options_json=json_set(options_json,'$.networkSettings.jumpSessionId','other')",[]).unwrap();
    assert!(f.remote_review().is_err());
}

#[cfg(target_os = "linux")]
#[path = "ssh_authentication_flows.rs"]
mod authentication_flows;

#[cfg(all(target_os = "linux", feature = "qa-release-trust-gates"))]
#[path = "ssh_authentication_hosted.rs"]
mod signed_authentication;

#[path = "ssh_hosted.rs"]
mod hosted;

#[cfg(target_os = "linux")]
#[path = "ssh_release_flows.rs"]
mod release;

#[cfg(target_os = "linux")]
#[path = "ssh_release_hosted.rs"]
mod public_hosted;

#[cfg(target_os = "linux")]
#[path = "ssh_text_flows.rs"]
mod text;
#[cfg(target_os = "linux")]
#[path = "ssh_text_hosted.rs"]
mod text_hosted;
#[cfg(target_os = "linux")]
#[path = "tunnel_flows.rs"]
mod tunnel_flows;
#[cfg(target_os = "linux")]
#[path = "tunnel_hosted.rs"]
mod tunnel_hosted;

#[tokio::test]
async fn r1566_ssh_and_sftp_reading_requires_the_original_live_confirmation() {
    for sftp in [false, true] {
        for cause in ["actor", "policy", "state", "missing", "cancelled"] {
            let f = remote(sftp);
            let op = f.remote_operation();
            assert_eq!(ssh::reading_id(&op.approval).unwrap(), op.id);
            let scope = if sftp {
                Scope::SftpVerify
            } else {
                Scope::SshRevision
            };
            let projection = ssh::comparison::projection(&op.approval, scope, true).unwrap();
            let change = match cause {
                "actor" => "UPDATE audit_log SET actor='another-window' WHERE operation_id=?1",
                "policy" => {
                    "UPDATE audit_log SET policy='worker.session.ssh.tree.v1' WHERE operation_id=?1"
                }
                "state" => "UPDATE audit_log SET result='ready' WHERE operation_id=?1",
                "missing" => "DELETE FROM audit_log WHERE operation_id=?1",
                _ => "",
            };
            if change.is_empty() {
                op.cancel();
            } else {
                assert_eq!(
                    f.owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .execute(change, [&op.id])
                        .unwrap(),
                    1
                );
            }
            assert!(ssh::reading_id(&op.approval).is_err(), "{cause}");
            assert!(op.ensure_current().is_err(), "{cause}");
            assert!(op.publish(projection).is_err(), "{cause}");
        }
    }
}

#[tokio::test]
async fn r1567_ready_remote_result_never_reopens_a_login_or_survives_changed_evidence() {
    for sftp in [false, true] {
        for alter_target in [false, true] {
            let f = remote(sftp);
            let op = f.remote_operation();
            let action = if sftp { SFTP_VERIFY } else { REVISION };
            let scope = if sftp {
                Scope::SftpVerify
            } else {
                Scope::SshRevision
            };
            let projection = ssh::comparison::projection(&op.approval, scope, true).unwrap();
            op.publish(projection).unwrap();
            op.ensure_current().unwrap();
            assert!(ssh::reading_id(&op.approval).is_err());
            if alter_target {
                f.damage_ready_target(&op);
            } else {
                assert_eq!(
                    f.owner
                        .store_guard()
                        .unwrap()
                        .conn
                        .execute(
                            "UPDATE audit_log SET result='reading' WHERE operation_id=?1",
                            [&op.id]
                        )
                        .unwrap(),
                    1
                );
            }
            assert!(op.ensure_current().is_err());
            assert!(!f.invoke(json!({"action":action,"operationId":op.id})).ok);
        }
    }
}

#[cfg(target_os = "linux")]
#[path = "ssh_tree_flows.rs"]
mod tree;

#[tokio::test]
async fn r1771_a_late_result_cannot_replace_a_second_read_of_the_same_target() {
    for sftp in [false, true] {
        let f = remote(sftp);
        let scope = if sftp {
            Scope::SftpVerify
        } else {
            Scope::SshRevision
        };
        let other = if sftp {
            Scope::SshRevision
        } else {
            Scope::SftpVerify
        };
        let first = f.remote_operation();
        let project = |same| ssh::comparison::projection(&first.approval, scope, same).unwrap();
        assert!(ssh::comparison::projection(&first.approval, other, true).is_err());
        let late = project(true);
        first.publish(project(false)).unwrap();
        let read = |op: &Operation| json!({"action":scope.action(), "operationId":op.id});
        assert_eq!(f.invoke(read(&first)).result.unwrap()["matches"], false);
        let second = f.remote_operation();
        assert_ne!(first.id, second.id);
        assert_eq!(
            first.approval.resource.digest(),
            second.approval.resource.digest()
        );
        assert!(second.publish(late).is_err());
        assert!(second.data.lock().unwrap().is_none());
        let valid = ssh::comparison::projection(&second.approval, scope, true).unwrap();
        second.publish(valid).unwrap();
        let reply = f.invoke(read(&second)).result.unwrap();
        assert_eq!(reply["operationId"], second.id);
        assert_eq!(reply["matches"], true);
        assert_eq!(reply.as_object().unwrap().len(), if sftp { 3 } else { 4 });
        assert!(!f.invoke(read(&second)).ok);
    }
}

#[tokio::test]
async fn r1772_revision_and_file_claims_require_the_original_ticket_operation_and_target() {
    for sftp in [false, true] {
        let f = remote(sftp);
        let op = f.remote_operation();
        let scope = if sftp {
            Scope::SftpVerify
        } else {
            Scope::SshRevision
        };
        let claim = json!({"action":scope.action(),"operationId":op.id});
        for bad in op.altered_comparisons() {
            assert!(op.publish(bad).is_err());
            assert!(op.data.lock().unwrap().is_none());
            assert_eq!(ssh::reading_id(&op.approval).unwrap(), op.id);
        }
        let valid = ssh::comparison::projection(&op.approval, scope, false).unwrap();
        op.publish(valid).unwrap();
        for bad in op.altered_comparisons() {
            let original = op.data.lock().unwrap().replace(bad).unwrap();
            assert!(!f.invoke(claim.clone()).ok);
            assert!(op.data.lock().unwrap().replace(original).is_some());
            op.ensure_current().unwrap();
        }
        assert_eq!(f.invoke(claim.clone()).result.unwrap()["matches"], false);
        assert!(!f.invoke(claim).ok);
    }
}
