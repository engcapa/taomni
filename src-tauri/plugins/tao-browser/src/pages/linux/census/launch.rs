//! Do not credit a renderer at fork. A clone still showing the worker's
//! argv can only keep the TAP paused until the same live process returns
//! in a fully authenticated census with the actual renderer role and BPF.
use super::{Census, Role, gap, refused, renderer_exit::Renderer};
use std::{
    collections::BTreeMap,
    io,
    os::{fd::AsRawFd, unix::net::UnixStream},
};

type Identity = (u32, u64);

pub(super) struct Fork {
    key: Identity,
    handle: Renderer,
}

fn denied() -> io::Error {
    gap("browser-renderer-fork-identity")
}

// OnBeforeChildProcessLaunch writes one byte before the zygote forks.
// A periodic /proc walk can start between monitor reads and see the child
// first. Only the next already queued byte on the original control stream
// is eligible. Never wait for a later intent or skip a different event.
fn take_queued_renderer(control: &UnixStream) -> bool {
    for flags in [libc::MSG_PEEK, 0] {
        let mut byte = 0u8;
        // SAFETY: the monitor is the sole reader. The borrowed descriptor
        // and one writable byte live through both non-blocking syscalls.
        let count = unsafe {
            libc::recv(
                control.as_raw_fd(),
                (&raw mut byte).cast(),
                1,
                libc::MSG_DONTWAIT | flags,
            )
        };
        if count != 1 || byte != b'r' {
            return false;
        }
    }
    true
}

impl Fork {
    pub(super) fn verify(&self, pinned: &BTreeMap<Identity, Renderer>) -> io::Result<()> {
        let verified = pinned
            .get(&self.key)
            .ok_or_else(|| gap("browser-renderer-fork-missing"))?;
        if !self.handle.same_live_process(verified)? {
            return Err(denied());
        }
        Ok(())
    }
}

impl Census {
    pub(super) fn defer_renderer(
        &mut self,
        key: Identity,
        parent: u32,
        pids: &[u32],
        control: Option<&UnixStream>,
    ) -> io::Result<()> {
        let requested = self.intent.get(&b'r').copied().unwrap_or_default();
        let known = self
            .observed
            .values()
            .filter(|&&v| v == Role::Child(b'r'))
            .count();
        if self.observed.contains_key(&key) {
            return Err(gap("browser-renderer-fork-reused"));
        }
        let queued =
            self.ready && self.vendor && self.launching.is_none() && requested as usize == known;
        if !queued && requested as usize != known + 1 {
            return Err(gap("browser-renderer-fork-count"));
        }
        // Missing identity is fatal here. A disappearing clone cannot pay
        // for another process's intent or a future reservation.
        let handle = Renderer::pin(key.0, parent, pids).map_err(|_| denied())?;
        if queued {
            if !control.is_some_and(take_queued_renderer) {
                return Err(gap("browser-renderer-fork-unannounced"));
            }
            self.intent(b'r')?;
        }
        if let Some(previous) = &self.launching {
            if previous.key != key || !previous.handle.same_live_process(&handle)? {
                return Err(denied());
            }
        } else {
            self.launching = Some(Fork { key, handle });
        }
        Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "browser-renderer-fork-pending",
        ))
    }

    pub fn intent(&mut self, tag: u8) -> io::Result<()> {
        let count = self.intent.entry(tag).or_default();
        *count = count.checked_add(1).ok_or_else(refused)?;
        if *count > 512 || matches!(tag, b'g' | b'n') && *count != 1 {
            return Err(gap("browser-service-restart"));
        }
        Ok(())
    }
    pub fn counts(&self) -> Vec<[u32; 2]> {
        b"zgnsrav"
            .iter()
            .map(|&tag| {
                [
                    self.intent.get(&tag).copied().unwrap_or_default(),
                    self.observed
                        .values()
                        .filter(|v| **v == Role::Child(tag))
                        .count() as u32,
                ]
            })
            .collect()
    }
    pub fn complete(&self, closed: u32) -> io::Result<()> {
        if self.launching.is_some() || !self.ready || self.diagnostic != (closed == 0) {
            return Err(refused());
        }
        self.reconcile()
    }
    pub(super) fn reconcile(&self) -> io::Result<()> {
        for tag in b"gnsrav" {
            let count = self
                .observed
                .values()
                .filter(|r| **r == Role::Child(*tag))
                .count();
            if count != self.intent.get(tag).copied().unwrap_or_default() as usize {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "browser-child-intent-gap",
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pages::linux::IMAGE;

    #[test]
    fn only_the_next_published_intent_can_pin_a_clone_during_a_live_walk() {
        use std::io::{Read, Write};
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(IMAGE), b"").unwrap();
        let pid = std::process::id();
        let pids = [pid, 3, 1];
        let (mut client, mut host) = UnixStream::pair().unwrap();
        let mut census = Census::new(pid, folder.path(), false, false, false, false).unwrap();
        census.vendor = true;
        let key = (pid, census.created);
        let attempt = |c: &mut Census, stream: &UnixStream| {
            c.defer_renderer(key, 42, &pids, Some(stream))
                .unwrap_err()
                .kind()
        };
        census.ready = true;
        assert_eq!(attempt(&mut census, &host), io::ErrorKind::Other);
        client.write_all(b"CrF").unwrap();
        assert_eq!(attempt(&mut census, &host), io::ErrorKind::Other);
        let mut byte = [0];
        host.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"C");
        census.ready = false;
        assert_eq!(attempt(&mut census, &host), io::ErrorKind::Other);
        census.ready = true;
        census.vendor = false;
        assert_eq!(attempt(&mut census, &host), io::ErrorKind::Other);
        census.vendor = true;
        assert_eq!(census.counts()[4], [0, 0]);
        for _ in 0..2 {
            assert_eq!(attempt(&mut census, &host), io::ErrorKind::WouldBlock);
            assert_eq!(census.counts()[4], [1, 0]);
            assert!(census.complete(1).is_err());
            assert!(
                census
                    .launching
                    .as_ref()
                    .unwrap()
                    .verify(&BTreeMap::new())
                    .is_err()
            );
        }
        host.read_exact(&mut byte).unwrap();
        assert_eq!(byte, *b"F");
        drop(client);
        assert!(!take_queued_renderer(&host));
    }

    #[test]
    fn one_announcement_may_only_pause_for_the_original_live_renderer() {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join(IMAGE), b"").unwrap();
        let pid = std::process::id();
        let mut census = Census::new(pid, folder.path(), false, false, false, false).unwrap();
        census.ready = true;
        let key = (pid, census.created);
        let pids = [pid, 3, 1];
        let reject = |error: io::Error| assert_ne!(error.kind(), io::ErrorKind::WouldBlock);
        reject(census.defer_renderer(key, 42, &pids, None).unwrap_err());
        census.intent(b'r').unwrap();
        census.observed.insert(key, Role::Child(b'z'));
        reject(census.defer_renderer(key, 42, &pids, None).unwrap_err());
        census.observed.clear();
        for _ in 0..2 {
            let error = census.defer_renderer(key, 42, &pids, None).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            assert_eq!(census.counts()[4], [1, 0]);
            assert!(census.observed.is_empty());
            assert!(census.complete(1).is_err());
        }
        reject(
            census
                .defer_renderer((pid, key.1 + 1), 42, &pids, None)
                .unwrap_err(),
        );
        reject(census.defer_renderer(key, 43, &pids, None).unwrap_err());
        reject(
            census
                .defer_renderer(key, 42, &[pid, 4, 1], None)
                .unwrap_err(),
        );
        let fork = census.launching.as_ref().unwrap();
        assert!(fork.verify(&BTreeMap::new()).is_err());
        let proof = |id, parent| BTreeMap::from([(id, Renderer::pin(pid, parent, &pids).unwrap())]);
        assert!(fork.verify(&proof(key, 43)).is_err());
        assert!(fork.verify(&proof((pid, key.1 + 1), 42)).is_err());
        fork.verify(&proof(key, 42)).unwrap();
        census.intent(b'r').unwrap();
        reject(census.defer_renderer(key, 42, &pids, None).unwrap_err());
    }
}
