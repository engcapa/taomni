//! A zygote can defer reaping an old document's renderer through navigation
//! or the final barrier. Pin it while it is alive. Only an exited, unreaped
//! leaf with the very same kernel identity may be left out of the live
//! topology. It never satisfies an outstanding launch.
use super::{field, gap, list, number, start};
use std::{
    fs, io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    path::Path,
};

pub(super) struct Renderer {
    handle: OwnedFd,
    parent: u32,
    namespace_pids: Vec<u32>,
}

fn denied() -> io::Error {
    gap("browser-renderer-retirement")
}

fn clean_exit(stat: &str) -> bool {
    // The comm field may contain spaces and parentheses. State is field
    // 3 and exit_code is field 52 in waitpid format. A nonzero status
    // (including a signal) is never an orderly renderer retirement.
    let Some((_, tail)) = stat.rsplit_once(") ") else {
        return false;
    };
    let fields: Vec<_> = tail.split_ascii_whitespace().collect();
    fields.first() == Some(&"Z") && fields.get(49) == Some(&"0")
}

impl Renderer {
    pub(super) fn pin(pid: u32, parent: u32, pids: &[u32]) -> io::Result<Self> {
        // SAFETY: a successful pidfd_open transfers one new file descriptor.
        let handle = unsafe {
            let raw = libc::syscall(libc::SYS_pidfd_open, pid, 0);
            if raw < 0 {
                return Err(io::Error::last_os_error());
            }
            OwnedFd::from_raw_fd(raw as i32)
        };
        let this = Self {
            handle,
            parent,
            namespace_pids: pids.to_vec(),
        };
        if this.poll(0)? != 0 {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(this)
    }

    pub(super) fn same_live_process(&self, current: &Self) -> io::Result<bool> {
        Ok(self.parent == current.parent
            && self.namespace_pids == current.namespace_pids
            && self.poll(0)? == 0
            && current.poll(0)? == 0)
    }

    fn poll(&self, wait_ms: i32) -> io::Result<i16> {
        let mut event = libc::pollfd {
            fd: self.handle.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: the descriptor and the one-element buffer live through poll.
        let result = unsafe { libc::poll(&mut event, 1, wait_ms) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(event.revents)
    }

    pub(super) fn confirm(&self, entry: &Path, pid: u32, born: u64, ppid: u32) -> io::Result<()> {
        if ppid != self.parent || self.namespace_pids.first() != Some(&pid) {
            return Err(denied());
        }
        let info = fs::read_to_string(format!("/proc/self/fdinfo/{}", self.handle.as_raw_fd()))?;
        let pinned: i64 = field(&info, "Pid")?.parse().map_err(|_| denied())?;
        // A child already reaped between reads will disappear from the
        // parent's next task listing. Repeat the full paused census then.
        if pinned == -1 {
            return Err(io::ErrorKind::NotFound.into());
        }
        if pinned != i64::from(pid) {
            return Err(denied());
        }
        // The leader can enter Z while the last worker is still leaving.
        // Keep TAP paused until the kernel reports the whole group exited.
        if self.poll(0)? != libc::POLLIN {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let status = fs::read_to_string(entry.join("status"))?;
        let task = entry.join("task").join(pid.to_string());
        if !field(&status, "State")?.starts_with('Z')
            || number(field(&status, "Tgid")?)? != pid
            || number(field(&status, "PPid")?)? != self.parent
            || list(field(&status, "NSpid")?)? != self.namespace_pids
            || !fs::read_to_string(task.join("children"))?.trim().is_empty()
            || !clean_exit(&fs::read_to_string(entry.join("stat"))?)
            || start(entry)? != born
        {
            return Err(denied());
        }
        let mut tasks = fs::read_dir(entry.join("task"))?;
        if number(field(&status, "Threads")?)? != 1
            || tasks.next().transpose()?.is_none_or(|t| t.path() != task)
            || tasks.next().transpose()?.is_some()
            || self.poll(0)? != libc::POLLIN
        {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    #[test]
    fn a_truncated_or_abnormal_exit_is_never_an_orderly_renderer() {
        let fields = "0 ".repeat(48);
        assert!(clean_exit(&format!("19 (name ) here) Z {fields}0\n")));
        for record in [
            format!("19 (name) Z {fields}"),
            format!("19 (name) Z {fields}256"),
            format!("19 (name) Z {fields}9"),
            format!("19 (name) X {fields}0"),
            format!("19 (name) R {fields}0"),
        ] {
            assert!(!clean_exit(&record));
        }
    }

    #[test]
    fn even_a_pinned_leaf_cannot_retire_after_a_failure_or_signal() {
        for signal in [false, true] {
            let mut child = Command::new("sh")
                .args(["-c", "read -r gate; exit 37"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let pid = child.id();
            let entry = std::path::PathBuf::from(format!("/proc/{pid}"));
            let status = fs::read_to_string(entry.join("status")).unwrap();
            let pids = list(field(&status, "NSpid").unwrap()).unwrap();
            let born = start(&entry).unwrap();
            let parent = std::process::id();
            let owner = Renderer::pin(pid, parent, &pids).unwrap();
            if signal {
                child.kill().unwrap();
            }
            drop(child.stdin.take());
            assert_eq!(owner.poll(3000).unwrap(), libc::POLLIN);
            let failure = owner.confirm(&entry, pid, born, parent).unwrap_err();
            assert_eq!(child.wait().unwrap().code(), (!signal).then_some(37));
            assert_eq!(failure.to_string(), "browser-renderer-retirement");
        }
    }

    #[test]
    fn only_the_pinned_dead_leaf_can_retire_before_its_parent_reaps_it() {
        let mut child = Command::new("cat")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let pid = child.id();
        let entry = std::path::PathBuf::from(format!("/proc/{pid}"));
        let status = fs::read_to_string(entry.join("status")).unwrap();
        let pids = list(field(&status, "NSpid").unwrap()).unwrap();
        let born = start(&entry).unwrap();
        let parent = std::process::id();
        let mut owner = Renderer::pin(pid, parent, &pids).unwrap();
        assert!(owner.confirm(&entry, pid, born, parent).is_err());
        drop(child.stdin.take());
        assert_eq!(owner.poll(3000).unwrap(), libc::POLLIN);
        // Successive live audits and the final barrier must independently verify
        // the same unreaped task. Another identity must never inherit its proof.
        owner.confirm(&entry, pid, born, parent).unwrap();
        owner.confirm(&entry, pid, born, parent).unwrap();
        assert!(owner.confirm(&entry, pid, born + 1, parent).is_err());
        assert!(owner.confirm(&entry, pid + 1, born, parent).is_err());
        assert!(owner.confirm(&entry, pid, born, parent + 1).is_err());
        owner.namespace_pids.push(1);
        assert!(owner.confirm(&entry, pid, born, parent).is_err());
        owner.namespace_pids.pop();
        assert!(child.wait().unwrap().success());
        assert_eq!(
            owner.confirm(&entry, pid, born, parent).unwrap_err().kind(),
            io::ErrorKind::NotFound
        );
    }
}
