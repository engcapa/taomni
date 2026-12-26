use super::*;

#[derive(Default)]
pub(super) struct ProdContractSshState {
    pub(super) commands: Mutex<Vec<String>>,
    pub(super) executions: Mutex<HashMap<String, (String, bool)>>,
    pub(super) probe_calls: AtomicUsize,
}

pub(super) struct ProdContractSshHandler {
    pub(super) expected_user: String,
    pub(super) expected_client_pub: String,
    pub(super) state: Arc<ProdContractSshState>,
}

impl server::Handler for ProdContractSshHandler {
    type Error = russh::Error;

    async fn auth_publickey(
        &mut self,
        user: &str,
        key: russh::server::VerifiedPublicKey<'_>,
    ) -> Result<server::Auth, Self::Error> {
        let fp = key.public_key.fingerprint(HashAlg::Sha256).to_string();
        if user == self.expected_user && fp == self.expected_client_pub {
            Ok(server::Auth::Accept)
        } else {
            Ok(server::Auth::reject())
        }
    }

    async fn channel_open_session(
        &mut self,
        _channel: Channel<server::Msg>,
        reply: server::ChannelOpenHandle,
        _session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        reply.accept().await;
        Ok(())
    }

    async fn exec_request(
        &mut self,
        channel: ChannelId,
        data: &[u8],
        session: &mut server::Session,
    ) -> Result<(), Self::Error> {
        let cmd = String::from_utf8_lossy(data).to_string();
        self.state.commands.lock().unwrap().push(cmd.clone());
        let parts = crate::orchestration::r5_regression_tests::ssh_argv(&cmd);
        let flag = |name: &str| {
            parts
                .windows(2)
                .find(|w| w[0] == name)
                .map(|w| w[1].clone())
        };
        let sub = parts.get(1).map(String::as_str).unwrap_or("");
        let exec_id = flag("--exec-id").unwrap_or_default();
        let (reply, code) = match sub {
            "probe" => {
                self.state.probe_calls.fetch_add(1, Ordering::SeqCst);
                (
                    json!({ "contract": "taomni-remote-exec.v1", "ready": true, "executor": parts.first().cloned().unwrap_or_default() }),
                    0u32,
                )
            }
            "start" => {
                let cid = "rcmd-prod-1".to_string();
                self.state
                    .executions
                    .lock()
                    .unwrap()
                    .insert(exec_id.clone(), (cid.clone(), false));
                (
                    json!({ "started": true, "contract": "taomni-remote-exec.v1", "remoteExecutionId": exec_id, "remoteCommandId": cid }),
                    0u32,
                )
            }
            "stop" | "status" => {
                let mut map = self.state.executions.lock().unwrap();
                if let Some((cid, stopped)) = map.get_mut(&exec_id) {
                    if sub == "stop" {
                        *stopped = true;
                    }
                    (
                        json!({ "remoteExecutionId": exec_id, "contract":"taomni-remote-exec.v1","remoteCommandId":cid,"stopped": *stopped, "exitCode": if *stopped { Some(0) } else { None }, "evidence": "prod_contract_v1" }),
                        0u32,
                    )
                } else {
                    (
                        json!({ "remoteExecutionId": exec_id, "stopped": false }),
                        1u32,
                    )
                }
            }
            _ => (json!({ "error": "unsupported" }), 1u32),
        };
        let _ = session.channel_success(channel);
        let _ = session.data(channel, reply.to_string().into_bytes());
        let _ = session.exit_status_request(channel, code);
        let _ = session.eof(channel);
        let _ = session.close(channel);
        Ok(())
    }
}
