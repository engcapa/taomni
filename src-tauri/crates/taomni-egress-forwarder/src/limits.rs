//! Bounded lifetime for native forwarders. Connection slots belong to each
//! profile and the process; RAII returns both on any cancellation or error.
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, sleep_until};

pub(super) const TOTAL: Duration = Duration::from_secs(8 * 60 * 60);
const IDLE: Duration = Duration::from_secs(5 * 60);
const PROFILE_CAP: usize = 64;
const PROCESS_CAP: usize = 256;

pub(super) struct Slots {
    local: Arc<Semaphore>,
    global: Arc<Semaphore>,
}
impl Slots {
    pub(super) fn new() -> Self {
        static GLOBAL: OnceLock<Arc<Semaphore>> = OnceLock::new();
        Self {
            local: Arc::new(Semaphore::new(PROFILE_CAP)),
            global: GLOBAL
                .get_or_init(|| Arc::new(Semaphore::new(PROCESS_CAP)))
                .clone(),
        }
    }
    pub(super) fn reserve(&self) -> Option<(OwnedSemaphorePermit, OwnedSemaphorePermit)> {
        let local = self.local.clone().try_acquire_owned().ok()?;
        let global = self.global.clone().try_acquire_owned().ok()?;
        Some((local, global))
    }
}

/// A single idle deadline for both directions. An active large download need
/// not send upstream data, and an upload need not receive response bytes yet.
pub(super) struct Activity {
    last: Mutex<Instant>,
    timeout: Duration,
}
impl Activity {
    pub(super) fn new() -> Self {
        Self::with_timeout(IDLE)
    }
    fn with_timeout(timeout: Duration) -> Self {
        Self {
            last: Mutex::new(Instant::now()),
            timeout,
        }
    }
    fn last(&self) -> std::sync::MutexGuard<'_, Instant> {
        self.last.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub(super) fn touch(&self) {
        *self.last() = Instant::now();
    }
    pub(super) async fn idle(&self) {
        loop {
            let deadline = *self.last() + self.timeout;
            sleep_until(deadline).await;
            if self.last().elapsed() >= self.timeout {
                return;
            }
        }
    }
    pub(super) async fn pump<R: AsyncRead + Unpin, W: AsyncWrite + Unpin>(
        &self,
        mut r: R,
        mut w: W,
    ) -> std::io::Result<()> {
        let mut b = [0u8; 16 * 1024];
        loop {
            let n = r.read(&mut b).await?;
            if n == 0 {
                return w.shutdown().await;
            }
            w.write_all(&b[..n]).await?;
            self.touch();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn slots_are_independent_across_profiles_and_return_to_the_shared_process_limit() {
        let global = Arc::new(Semaphore::new(2));
        let a = Slots {
            local: Arc::new(Semaphore::new(1)),
            global: global.clone(),
        };
        let b = Slots {
            local: Arc::new(Semaphore::new(2)),
            global,
        };
        let first = a.reserve().unwrap();
        assert!(a.reserve().is_none());
        let second = b.reserve().unwrap();
        assert!(b.reserve().is_none());
        drop(first);
        let next = b.reserve().unwrap();
        assert!(a.reserve().is_none());
        drop((second, next));
        assert!(a.reserve().is_some());
    }
    #[tokio::test]
    async fn bytes_are_preserved_half_close_completes_and_idle_does_not_need_traffic() {
        let a = Activity::with_timeout(Duration::from_millis(1));
        let (mut src, read) = tokio::io::duplex(64);
        let (write, mut dst) = tokio::io::duplex(64);
        src.write_all(b"normal transfer").await.unwrap();
        src.shutdown().await.unwrap();
        a.pump(read, write).await.unwrap();
        let mut b = Vec::new();
        dst.read_to_end(&mut b).await.unwrap();
        assert_eq!(b, b"normal transfer");
        tokio::time::timeout(Duration::from_secs(2), a.idle())
            .await
            .unwrap();
    }
}
