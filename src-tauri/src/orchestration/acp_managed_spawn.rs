//! Managed ACP's sealed images must enter only the owned spawn path.
//! Command's ordinary builder methods are shared with other transports;
//! an accidental dereferenced spawn/output/status still fails pre-exec.
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tokio::process::{Child, Command};

pub(in crate::orchestration) struct Permit(Arc<AtomicBool>);

impl Permit {
    pub(in crate::orchestration) fn install(command: &mut Command) -> Self {
        let live = Arc::new(AtomicBool::new(false));
        let child = live.clone();
        // SAFETY: before exec inspect only lock-free inherited memory,
        // returning a raw OS error on the denied path. No allocations,
        // locks, host lookups or borrowed caller authority in the child.
        unsafe {
            command.pre_exec(move || {
                if child.load(Ordering::Acquire) {
                    Ok(())
                } else {
                    Err(io::Error::from_raw_os_error(libc::EPERM))
                }
            });
        }
        Self(live)
    }

    // The owned PreparedCommand calls this only after its source checks.
    // The forked child inherits the true sample during precisely this
    // synchronous spawn; in the parent it is retired on every exit path.
    pub(in crate::orchestration) fn spawn(&self, command: &mut Command) -> io::Result<Child> {
        if self.0.swap(true, Ordering::AcqRel) {
            return Err(io::Error::from_raw_os_error(libc::EPERM));
        }
        struct Reset<'a>(&'a AtomicBool);
        impl Drop for Reset<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = Reset(&self.0);
        command.spawn()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn r2935_raw_command_cannot_exec_before_or_after_owned_spawn() {
        // Only the inert local test program. No namespace or provider.
        let mut command = Command::new("/bin/true");
        let permit = Permit::install(&mut command);
        assert_eq!(
            command.spawn().unwrap_err().raw_os_error(),
            Some(libc::EPERM)
        );
        assert!(
            permit
                .spawn(&mut command)
                .unwrap()
                .wait()
                .await
                .unwrap()
                .success()
        );
        assert_eq!(
            command.status().await.unwrap_err().raw_os_error(),
            Some(libc::EPERM)
        );
        assert_eq!(
            command.output().await.unwrap_err().raw_os_error(),
            Some(libc::EPERM)
        );
    }
}
