//! Background transfers belong to the writer, not a WebView. Keep the
//! HTTP route only for the life of the job and serialize Stop with rename.
use super::{
    COMMAND, Error, Model, Owner, Result, catalog, denied,
    disk::{Folder, RESERVE, Stamp},
    issue,
};
use crate::orchestration::{
    domain_download::{Download, Monitor, Step, hash_partial, transfer},
    https_route::Route,
};
use serde_json::{Value, json};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub(super) struct Job {
    pub id: String,
    stop: AtomicBool,
    state: Mutex<Progress>,
}

struct Progress {
    phase: &'static str,
    bytes: u64,
    restarted: bool,
    published: bool,
    done: bool,
    receipt: Option<Stamp>,
    problem: Option<&'static str>,
}

impl Job {
    pub fn new(id: String, bytes: u64, local: bool) -> Arc<Self> {
        Arc::new(Self {
            id,
            stop: AtomicBool::new(false),
            state: Mutex::new(Progress {
                phase: if local { "verifying" } else { "connecting" },
                bytes,
                restarted: false,
                published: false,
                done: false,
                receipt: None,
                problem: None,
            }),
        })
    }
    pub fn stop(&self) -> bool {
        let mut p = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if p.done || p.published {
            return false;
        }
        self.stop.store(true, Ordering::Release);
        p.phase = "stopping";
        true
    }
    pub fn running(&self) -> bool {
        !self.state.lock().unwrap_or_else(|e| e.into_inner()).done
    }
    pub fn reserved(&self, size: u64) -> Result<u64> {
        let p = self.state.lock().map_err(|_| denied())?;
        Ok(if p.done {
            0
        } else {
            size.saturating_sub(p.bytes)
        })
    }
    pub fn project(&self, row: &mut Value, stamp: Option<&Stamp>) -> Result<()> {
        let p = self.state.lock().map_err(|_| denied())?;
        if p.done && p.receipt.as_ref() != stamp {
            return Ok(());
        }
        if !p.done {
            row["receivedBytes"] = json!(p.bytes);
        }
        row["phase"] = json!(p.phase);
        row["jobId"] = json!(self.id);
        row["restarted"] = json!(p.restarted);
        row["problem"] = json!(p.problem);
        Ok(())
    }

    fn finish(&self, stamp: Option<Stamp>, result: Result<()>) {
        let mut p = self.state.lock().unwrap_or_else(|e| e.into_inner());
        p.done = true;
        let matches = p.receipt == stamp;
        p.receipt = stamp;
        if self.stop.load(Ordering::Acquire) && !p.published {
            p.phase = "cancelled";
        } else if let Err(e) = result {
            p.phase = "failed";
            p.problem = Some(reason(&e));
        } else if matches && p.receipt.as_ref().is_some_and(|s| s.installed) {
            p.phase = "ready";
        } else {
            p.phase = "failed";
            p.problem = Some("file");
        }
    }
}

fn reason(error: &Error) -> &'static str {
    match error.message_key.as_str() {
        "orch.error.checksumMismatch" => "digest",
        "orch.error.invalidContentRange" => "range",
        "orch.error.downloadRedirect" => "source",
        "orch.error.downloadHttpStatus" => "http",
        "orch.error.downloadProxyOrNetFailed" | "orch.error.downloadStreamErr" => "network",
        "orch.error.proxyUnavailable" => "proxy",
        "orch.error.modelSpace" => "space",
        "orch.error.partialWriteErr" => "write",
        _ => "file",
    }
}

pub(super) struct Work {
    pub owner: Arc<Owner>,
    pub epoch: u64,
    pub folder: Folder,
    pub model: &'static Model,
    pub stamp: Option<Stamp>,
    pub job: Arc<Job>,
    pub route: Option<Arc<Route>>,
}

impl Work {
    fn check(&self) -> Result<()> {
        if self.job.stop.load(Ordering::Acquire) {
            return Err(denied());
        }
        self.folder.verify()?;
        if let Some(route) = &self.route {
            route.check()?;
        }
        let _guard = self.owner.authority_guard(COMMAND, self.epoch)?;
        Ok(())
    }
    async fn run(&self) -> Result<()> {
        self.check()?;
        if self.folder.inspect(self.model)? != self.stamp {
            return Err(denied());
        }
        let dest = self.folder.path(self.model, true);
        if let Some(route) = &self.route {
            let url = self.model.url();
            let part = self.folder.path(self.model, false);
            let download = Download {
                url: &url,
                dest_path: &dest,
                partial_path: &part,
                expected_sha256: &self.model.sha256,
                expected_bytes: Some(self.model.bytes),
            };
            let receipt = transfer(download, &route.client, &self.job.stop, self).await?;
            if receipt.bytes_received != self.model.bytes || receipt.sha256_hex != self.model.sha256
            {
                return Err(denied());
            }
        } else {
            let (stamp, file) = Stamp::read(&dest, true)?;
            if Some(&stamp) != self.stamp.as_ref() || stamp.bytes != self.model.bytes {
                return Err(denied());
            }
            let mut input = tokio::fs::File::from_std(file);
            let (size, digest) = hash_partial(&mut input, &self.job.stop).await?;
            if size != stamp.bytes || digest != self.model.sha256 {
                return Err(issue("orch.error.checksumMismatch"));
            }
            if self.folder.inspect(self.model)?.as_ref() != Some(&stamp) {
                return Err(denied());
            }
            self.job.state.lock().map_err(|_| denied())?.receipt = Some(stamp);
        }
        Ok(())
    }

    pub fn start(self) {
        tauri::async_runtime::spawn(async move {
            let result = self.supervise().await;
            let stamp = self.folder.inspect(self.model).ok().flatten();
            self.job.finish(stamp, result);
        });
    }

    async fn supervise(&self) -> Result<()> {
        let run = self.run();
        tokio::pin!(run);
        let mut timer = tokio::time::interval(std::time::Duration::from_secs(1));
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                r=&mut run=>return r,
                _=timer.tick()=>{
                    self.check()?;
                    if self.route.is_some() && self.folder.free()?<RESERVE {
                        return Err(issue("orch.error.modelSpace"));
                    }
                }
            }
        }
    }
}

impl Monitor for Work {
    fn before_io(&self) -> Result<()> {
        self.check()
    }
    fn allow_redirect(&self, url: &reqwest::Url) -> bool {
        catalog::redirect(url)
    }
    fn progress(&self, step: Step, bytes: u64, restarted: bool) {
        let mut p = self.job.state.lock().unwrap_or_else(|e| e.into_inner());
        if !self.job.stop.load(Ordering::Acquire) {
            p.phase = match step {
                Step::Connecting => "connecting",
                Step::Downloading => "downloading",
                Step::Verifying => "verifying",
            };
            p.bytes = bytes;
            p.restarted = restarted;
        }
    }
    fn publish(
        &self,
        identity: &str,
        modified: std::time::SystemTime,
        rename: &mut dyn FnMut() -> Result<()>,
    ) -> Result<()> {
        let route = self.route.as_ref().ok_or_else(denied)?;
        self.folder.verify()?;
        route.while_current(|| {
            let _guard = self.owner.authority_guard(COMMAND, self.epoch)?;
            let mut p = self.job.state.lock().map_err(|_| denied())?;
            if self.job.stop.load(Ordering::Acquire)
                || p.done
                || p.published
                || p.bytes != self.model.bytes
            {
                return Err(denied());
            }
            let mut stamp = self.folder.inspect(self.model)?.ok_or_else(denied)?;
            if stamp.installed
                || stamp.bytes != p.bytes
                || stamp.identity != identity
                || stamp.modified != modified
            {
                return Err(denied());
            }
            rename()?;
            stamp.installed = true;
            p.receipt = Some(stamp);
            p.published = true;
            Ok(())
        })?
    }
}
