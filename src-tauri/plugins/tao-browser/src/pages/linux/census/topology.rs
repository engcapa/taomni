//! Check actual parentage and namespace separation before consuming any
//! bootstrap receipts. A broker title or a service-like command by itself
//! never grants a role.
use super::{Role, classify, field, gap, ns, number, proof::Evidence};
use crate::pages::linux::NAMESPACE_SDK;
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::Path,
};

#[derive(Default)]
pub(super) struct Tree {
    roles: BTreeMap<u32, Role>,
    groups: BTreeMap<u32, [u64; 3]>,
    proofs: BTreeSet<(u8, bool, u32)>,
    services: BTreeMap<u8, u32>,
    brokers: BTreeSet<u8>,
}

impl Tree {
    pub fn classify(
        &self,
        entry: &Path,
        ppid: u32,
        fields: &[&str],
        diagnostic: bool,
    ) -> io::Result<Role> {
        if diagnostic || !NAMESPACE_SDK {
            return classify(fields, diagnostic);
        }
        let parent = self
            .roles
            .get(&ppid)
            .ok_or_else(|| gap("browser-parent-lost"))?;
        if let Role::Child(tag @ (b'n' | b'g')) = *parent {
            if fields == ["--type=broker"]
                || tag == b'g' && fields == ["--type=gpu-process-broker"]
                || tag == b'n' && fields == ["--type=utility-broker"]
            {
                return Ok(Role::Broker(tag));
            }
            return Err(gap("browser-unclassified-service-child"));
        }
        let result = classify(fields, diagnostic)?;
        match (*parent, result) {
            (Role::Init, Role::Browser)
            | (Role::Browser | Role::Child(b'z'), Role::Child(b'z'))
            | (Role::Child(b'z'), Role::Child(b'r' | b's' | b'a' | b'v')) => Ok(result),
            (Role::Browser, Role::Child(tag @ (b'n' | b'g')))
                if fs::read_to_string(entry.join("comm"))?.trim_end() == "tao-pid-guard" =>
            {
                Ok(Role::Keeper(tag))
            }
            (Role::Keeper(owner), Role::Child(tag)) if owner == tag => Ok(result),
            _ => Err(gap("browser-unexpected-parent")),
        }
    }

    // Direct exec uses the private per-launch namespaces. Verify the
    // browser is the sole creator of all CEF children in that namespace.
    pub fn record_diagnostic(
        &mut self,
        entry: &Path,
        pid: u32,
        parent: u32,
        role: Role,
    ) -> io::Result<()> {
        let scopes = [ns(entry, "user")?, ns(entry, "net")?, ns(entry, "pid")?];
        let owner = self.roles.get(&parent).copied();
        let valid = match (owner, role) {
            (None, Role::Guard) => self.roles.is_empty(),
            (Some(Role::Guard), Role::Init) => self
                .groups
                .get(&parent)
                .is_some_and(|ns| ns[..2] == scopes[..2] && ns[2] != scopes[2]),
            (Some(Role::Init), Role::Browser)
            | (Some(Role::Browser), Role::Child(b'r' | b's' | b'n' | b'g')) => {
                self.groups.get(&parent) == Some(&scopes)
            }
            _ => false,
        };
        if !valid || self.roles.insert(pid, role).is_some() {
            return Err(gap("browser-diagnostic-parent"));
        }
        self.groups.insert(pid, scopes);
        Ok(())
    }
    pub fn complete_diagnostic(&self) -> io::Result<()> {
        for required in [
            Role::Guard,
            Role::Init,
            Role::Browser,
            Role::Child(b'n'),
            Role::Child(b'g'),
        ] {
            if self
                .roles
                .values()
                .filter(|role| **role == required)
                .count()
                != 1
            {
                return Err(gap("browser-diagnostic-owner"));
            }
        }
        Ok(())
    }

    fn guard(&self, parent: u32, pid: u32) -> io::Result<()> {
        let folder = format!("/proc/{parent}");
        let descriptor = fs::read_to_string(format!("{folder}/fdinfo/3"))?;
        if number(field(&descriptor, "Pid")?)? != pid
            || fs::read_link(format!("{folder}/fd/3"))? != Path::new("anon_inode:[pidfd]")
            || fs::read_dir(format!("{folder}/fd"))?.count() != 1
            || fs::read_dir(format!("{folder}/task"))?.count() != 1
        {
            return Err(gap("browser-guard-owner"));
        }
        Ok(())
    }

    pub fn record(
        &mut self,
        entry: &Path,
        pid: u32,
        parent: u32,
        role: Role,
        pids: &[u32],
        status: &str,
        floor: u32,
    ) -> io::Result<()> {
        if !NAMESPACE_SDK {
            return Ok(());
        }
        if self.roles.insert(pid, role).is_some() || pids.is_empty() {
            return Err(gap("browser-duplicate-process"));
        }
        let scopes = [ns(entry, "user")?, ns(entry, "net")?, ns(entry, "pid")?];
        let worker =
            role == Role::Child(b'z') && self.roles.get(&parent) == Some(&Role::Child(b'z'));
        if !matches!(role, Role::Guard | Role::Init | Role::Browser) {
            let parent_scope = self
                .groups
                .get(&parent)
                .ok_or_else(|| gap("browser-unattributed-scopes"))?;
            if worker {
                if *parent_scope != scopes || pids.last() == Some(&1) {
                    return Err(gap("browser-zygote-namespace"));
                }
            } else {
                for (i, value) in scopes.iter().enumerate() {
                    if i == 2 && matches!(role, Role::Keeper(_)) {
                        if *value != parent_scope[i] || pids.last() == Some(&1) {
                            return Err(gap("browser-guard-namespace"));
                        }
                    } else if self.groups.values().any(|row| row[i] == *value) {
                        return Err(gap("browser-reused-child-namespace"));
                    }
                }
                if !matches!(role, Role::Keeper(_)) && pids.last() != Some(&1) {
                    return Err(gap("browser-missing-child-init"));
                }
            }
        }
        self.groups.insert(pid, scopes);
        let filters = number(field(status, "Seccomp_filters")?)?;
        match role {
            Role::Child(b'z') => {
                if filters != floor + 2 {
                    return Err(gap("browser-zygote-filter-stack"));
                }
                self.proofs.insert((b'z', worker, pid));
            }
            Role::Keeper(_) if filters != floor + 1 => {
                return Err(gap("browser-guard-filter-stack"));
            }
            Role::Child(tag @ (b'n' | b'g')) => {
                self.guard(parent, pid)?;
                if self.services.insert(tag, pid).is_some() {
                    return Err(gap("browser-duplicate-service"));
                }
                self.proofs.insert((tag, false, pid));
            }
            Role::Broker(tag) => {
                if self.services.get(&tag) != Some(&parent)
                    || !self.brokers.insert(tag)
                    || fs::read_dir(entry.join("task"))?.count() != 1
                {
                    return Err(gap("browser-broker-mismatch"));
                }
            }
            _ => (),
        }
        Ok(())
    }

    pub fn authenticate(&self, evidence: &mut Evidence) -> io::Result<()> {
        let expected = BTreeSet::from([(b'g', false), (b'n', false), (b'z', false), (b'z', true)]);
        if self.proofs.len() != expected.len()
            || self
                .proofs
                .iter()
                .map(|&(tag, worker, _)| (tag, worker))
                .collect::<BTreeSet<_>>()
                != expected
            || self.brokers != BTreeSet::from([b'g', b'n'])
            || self
                .roles
                .values()
                .filter(|role| matches!(role, Role::Keeper(_)))
                .count()
                != 2
        {
            return Err(gap("browser-incomplete-private-services"));
        }
        for &(role, worker, pid) in &self.proofs {
            evidence.check(pid, role, worker)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_brokers_and_duplicate_zygotes_fail_before_challenging_processes() {
        let mut tree = Tree::default();
        let mut receipts = Evidence::default();
        tree.proofs = BTreeSet::from([
            (b'g', false, 3),
            (b'n', false, 4),
            (b'z', false, 5),
            (b'z', true, 6),
        ]);
        assert!(tree.authenticate(&mut receipts).is_err());
        tree.brokers = BTreeSet::from([b'g', b'n']);
        tree.roles.insert(1, Role::Keeper(b'g'));
        tree.roles.insert(2, Role::Keeper(b'n'));
        tree.proofs.insert((b'z', false, 7));
        assert!(tree.authenticate(&mut receipts).is_err());
    }
}
