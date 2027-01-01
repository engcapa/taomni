//! Read the real tree, not just child-launch announcements. Pin each process
//! by start time. A nested user namespace alone cannot satisfy capability or
//! seccomp checks, and our entry filter never counts as Chromium's policy.
use super::{IMAGE, refused};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

fn gap(reason: &'static str) -> io::Error {
    io::Error::other(reason)
}
fn field<'a>(data: &'a str, name: &str) -> io::Result<&'a str> {
    data.lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(':').map(str::trim))
        .ok_or_else(refused)
}
fn number(s: &str) -> io::Result<u32> {
    s.parse().map_err(|_| refused())
}
fn list(s: &str) -> io::Result<Vec<u32>> {
    s.split_ascii_whitespace().map(number).collect()
}
fn start(entry: &Path) -> io::Result<u64> {
    let data = fs::read_to_string(entry.join("stat"))?;
    let fields = data.rsplit_once(") ").ok_or_else(refused)?.1;
    fields
        .split_ascii_whitespace()
        .nth(19)
        .ok_or_else(refused)?
        .parse()
        .map_err(|_| refused())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Role {
    Guard,
    Init,
    Browser,
    Child(u8),
}

fn classify(args: &[u8], diagnostic: bool) -> io::Result<Role> {
    let mut role = None;
    let mut subtype = None;
    let mut sandbox = None;
    let mut disabled = false;
    let mut fatal = false;
    for arg in args.split(|v| *v == 0).skip(1) {
        let s = std::str::from_utf8(arg).map_err(|_| refused())?;
        if s == "--no-sandbox" && !disabled {
            disabled = true;
            continue;
        }
        if [
            "--disable-gpu-sandbox",
            "--single-process",
            "--in-process-gpu",
            "--ignore-certificate-errors",
            "--no-zygote-sandbox",
            "--disable-namespace-sandbox",
            "--disable-seccomp-filter-sandbox",
            "--no-sandbox",
            "--remote-debugging",
            "--disable-web-security",
            "--enable-media-stream",
            "--force-webrtc-ip-handling-policy",
            "--disable-quic",
        ]
        .iter()
        .any(|prefix| s.starts_with(prefix))
        {
            return Err(gap("browser-unsafe-child-switch"));
        }
        if s == "--gpu-sandbox-failures-fatal=yes" {
            fatal = true;
        }
        for (prefix, slot) in [
            ("--type=", &mut role),
            ("--utility-sub-type=", &mut subtype),
            ("--service-sandbox-type=", &mut sandbox),
        ] {
            if let Some(value) = s.strip_prefix(prefix)
                && (value.is_empty() || slot.replace(value).is_some())
            {
                return Err(refused());
            }
        }
    }
    if role.is_none() && subtype.is_none() && sandbox.is_none() && !disabled {
        return Ok(Role::Browser);
    }
    if diagnostic != disabled {
        return Err(gap("browser-sandbox-mode-mismatch"));
    }
    let tag = match (role, subtype, sandbox) {
        (Some("renderer"), None, None) => b'r',
        (Some("gpu-process"), None, None) if diagnostic || fatal => b'g',
        (Some("zygote"), None, None) => b'z',
        (Some("utility"), Some("network.mojom.NetworkService"), Some("network")) => b'n',
        (Some("utility"), Some("storage.mojom.StorageService"), Some("utility")) => b's',
        (Some("utility"), Some("audio.mojom.AudioService"), Some("audio")) if !diagnostic => b'a',
        (
            Some("utility"),
            Some("video_capture.mojom.VideoCaptureService"),
            Some("video_capture"),
        ) if !diagnostic => b'v',
        _ => return Err(gap("browser-unknown-child-role")),
    };
    Ok(Role::Child(tag))
}

fn credentials(text: &str, role: Role, diagnostic: bool, floor: u32) -> io::Result<()> {
    if list(field(text, "Uid")?)? != [unsafe { libc::getuid() }; 4]
        || list(field(text, "Gid")?)? != [unsafe { libc::getgid() }; 4]
        || field(text, "NoNewPrivs")? != "1"
    {
        return Err(gap("browser-private-user-unverified"));
    }
    for name in ["CapInh", "CapPrm", "CapEff", "CapAmb"] {
        let bits = u64::from_str_radix(field(text, name)?, 16).map_err(|_| refused())?;
        if bits != 0 {
            return Err(gap(if role == Role::Child(b'z') && bits == 1 << 21 {
                "browser-zygote-sys-admin"
            } else {
                "browser-child-capability"
            }));
        }
    }
    if let Role::Child(tag) = role {
        let count = number(field(text, "Seccomp_filters")?)?;
        if diagnostic {
            if count != floor {
                return Err(gap("browser-diagnostic-seccomp-mismatch"));
            }
        } else {
            let inherited = u32::from(matches!(tag, b'z' | b'r' | b's'));
            if field(text, "Seccomp")? != "2" || count <= floor + inherited {
                return Err(gap(if tag == b'z' {
                    "browser-zygote-seccomp-unverified"
                } else {
                    "browser-child-seccomp-unverified"
                }));
            }
        }
    }
    Ok(())
}

fn same_image(path: &Path, expected: &fs::Metadata) -> io::Result<()> {
    let actual = fs::metadata(path)?;
    if actual.dev() != expected.dev() || actual.ino() != expected.ino() {
        return Err(gap("browser-image-changed"));
    }
    Ok(())
}

fn ns(entry: &Path, name: &str) -> io::Result<u64> {
    Ok(entry.join("ns").join(name).metadata()?.ino())
}

pub(super) struct Census {
    owner: u32,
    created: u64,
    binary: fs::Metadata,
    library: PathBuf,
    diagnostic: bool,
    floor: u32,
    intent: BTreeMap<u8, u32>,
    observed: BTreeMap<(u32, u64), Role>,
    critical: BTreeSet<(u32, u64)>,
    ready: bool,
}

impl Census {
    pub fn new(pid: u32, base: &Path, diagnostic: bool) -> io::Result<Self> {
        let entry = PathBuf::from(format!("/proc/{pid}"));
        let status = fs::read_to_string("/proc/self/status")?;
        Ok(Self {
            owner: pid,
            created: start(&entry)?,
            binary: base.join(IMAGE).metadata()?,
            library: base.join("libcef.so"),
            diagnostic,
            floor: number(field(&status, "Seccomp_filters")?)?,
            intent: BTreeMap::new(),
            observed: BTreeMap::new(),
            critical: BTreeSet::new(),
            ready: false,
        })
    }
    pub fn owner(&self) -> io::Result<()> {
        let entry = PathBuf::from(format!("/proc/{}", self.owner));
        same_image(&entry.join("exe"), &self.binary)?;
        if start(&entry)? != self.created
            || ns(&entry, "net")? == ns(Path::new("/proc/self"), "net")?
        {
            return Err(gap("browser-linux-namespace"));
        }
        credentials(
            &fs::read_to_string(entry.join("status"))?,
            Role::Guard,
            self.diagnostic,
            self.floor,
        )
    }
    pub fn intent(&mut self, tag: u8) -> io::Result<()> {
        let count = self.intent.entry(tag).or_default();
        *count = count.checked_add(1).ok_or_else(refused)?;
        if *count > 512 || matches!(tag, b'g' | b'n') && *count != 1 {
            return Err(gap("browser-service-restart"));
        }
        Ok(())
    }
    fn sample(&mut self) -> io::Result<()> {
        self.owner()?;
        let parent = Path::new("/proc/self");
        let mut todo = VecDeque::from([(self.owner, std::process::id(), Role::Guard)]);
        let mut seen = BTreeSet::new();
        let mut critical = BTreeSet::new();
        let mut roles = BTreeSet::new();
        let mut renderer = false;
        while let Some((pid, ppid, expected)) = todo.pop_front() {
            if seen.len() >= 256 || !seen.insert(pid) {
                return Err(refused());
            }
            let entry = PathBuf::from(format!("/proc/{pid}"));
            let stamp = start(&entry)?;
            let status = fs::read_to_string(entry.join("status"))?;
            if number(field(&status, "PPid")?)? != ppid
                || number(field(&status, "Tgid")?)? != pid
                || field(&status, "State")?.starts_with(['Z', 'X'])
            {
                return Err(gap("browser-process-ownership"));
            }
            let pids = list(field(&status, "NSpid")?)?;
            let role = match expected {
                Role::Guard => Role::Guard,
                Role::Init if pids.last() == Some(&1) => Role::Init,
                Role::Init => return Err(refused()),
                _ => classify(&fs::read(entry.join("cmdline"))?, self.diagnostic)?,
            };
            if role == Role::Browser && pids.last() != Some(&2) {
                return Err(gap("browser-process-owner-changed"));
            }
            if !matches!(role, Role::Guard)
                && (pids.len() < 2 || ns(&entry, "pid")? == ns(parent, "pid")?)
            {
                return Err(gap("browser-pid-namespace"));
            }
            for (kind, me) in [
                ("uid_map", unsafe { libc::getuid() }),
                ("gid_map", unsafe { libc::getgid() }),
            ] {
                if list(&fs::read_to_string(entry.join(kind))?)? != [me, me, 1] {
                    return Err(gap("browser-user-mapping"));
                }
            }
            if ns(&entry, "user")? == ns(parent, "user")?
                || ns(&entry, "net")? == ns(parent, "net")?
                || fs::read_to_string(entry.join("setgroups"))?.trim() != "deny"
            {
                return Err(gap("browser-private-namespace"));
            }
            credentials(&status, role, self.diagnostic, self.floor)?;
            same_image(&entry.join("exe"), &self.binary)?;
            if let Role::Child(tag) = role {
                roles.insert(tag);
                renderer |= tag == b'r';
                if matches!(tag, b'g' | b'n' | b'z') {
                    critical.insert((pid, stamp));
                }
            } else {
                critical.insert((pid, stamp));
            }
            let prev = self.observed.get(&(pid, stamp));
            if prev.is_some_and(|r| *r != role) {
                return Err(gap("browser-child-role-changed"));
            }
            if prev.is_none() {
                let maps = fs::read_to_string(entry.join("maps"))?;
                if !maps
                    .lines()
                    .any(|line| line.ends_with(self.library.as_os_str().to_str().unwrap_or("\0")))
                {
                    return Err(gap("browser-unverified-cef-image"));
                }
                self.observed.insert((pid, stamp), role);
            }
            for task in fs::read_dir(entry.join("task"))? {
                let thread = task?.path();
                let details = fs::read_to_string(thread.join("status"))?;
                if number(field(&details, "Tgid")?)? != pid {
                    return Err(refused());
                }
                credentials(&details, role, self.diagnostic, self.floor)?;
                let children = list(&fs::read_to_string(thread.join("children"))?)?;
                for child in children {
                    todo.push_back((
                        child,
                        pid,
                        if role == Role::Guard {
                            Role::Init
                        } else {
                            Role::Browser
                        },
                    ));
                }
            }
            if start(&entry)? != stamp {
                return Err(refused());
            }
        }
        if !self.critical.is_subset(&critical) {
            return Err(gap("browser-critical-child-lost"));
        }
        if !roles.contains(&b'n')
            || !roles.contains(&b'g')
            || !self.diagnostic && !roles.contains(&b'z')
            || !self.ready && !renderer
        {
            return Err(gap("browser-incomplete-role-census"));
        }
        self.critical = critical;
        Ok(())
    }

    pub fn establish(&mut self) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            match self.sample() {
                Ok(()) => break,
                Err(e) if Instant::now() >= until => return Err(e),
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
        self.ready = true;
        Ok(())
    }

    pub fn audit(&mut self) -> io::Result<()> {
        if !self.ready {
            return Err(refused());
        }
        self.sample()
    }
    pub fn complete(&self, closed: u32) -> io::Result<()> {
        if !self.ready || self.diagnostic != (closed == 0) {
            return Err(refused());
        }
        for tag in b"gnsrav" {
            let count = self
                .observed
                .values()
                .filter(|r| **r == Role::Child(*tag))
                .count();
            if count != self.intent.get(tag).copied().unwrap_or_default() as usize {
                return Err(gap("browser-child-intent-gap"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roles_do_not_admit_extra_switches_or_undifferentiated_services() {
        let args=b"cef\0--type=utility\0--utility-sub-type=network.mojom.NetworkService\0--service-sandbox-type=network\0";
        assert_eq!(classify(args, false).unwrap(), Role::Child(b'n'));
        assert!(classify(args, true).is_err());
        for extra in [
            "--no-sandbox",
            "--service-sandbox-type=network",
            "--type=renderer",
            "--remote-debugging-port=0",
        ] {
            assert!(classify(&[&args[..], extra.as_bytes()].concat(), false).is_err());
        }
        assert!(
            classify(
                b"cef\0--type=utility\0--utility-sub-type=x.mojom.Anything\0",
                false
            )
            .is_err()
        );
        assert!(classify(b"cef\0--type=renderer\0--no-sandbox\0", true).is_ok());
    }
    #[test]
    fn kernel_privileges_and_inherited_policies_are_never_positive_sandbox_evidence() {
        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };
        let status = format!(
            "Uid: {uid} {uid} {uid} {uid}\nGid: {gid} {gid} {gid} {gid}\nNoNewPrivs: 1\nCapInh: 0\nCapPrm: 0\nCapEff: 0\nCapAmb: 0\nSeccomp: 2\nSeccomp_filters: 3"
        );
        assert!(credentials(&status, Role::Child(b'r'), false, 1).is_ok());
        assert!(credentials(&status, Role::Child(b'r'), true, 1).is_err());
        assert!(credentials(&status, Role::Child(b'z'), false, 2).is_err());
        assert!(
            credentials(
                &status.replace("CapEff: 0", "CapEff: 200000"),
                Role::Child(b'z'),
                false,
                1
            )
            .is_err()
        );
        assert!(
            credentials(
                &status.replace("NoNewPrivs: 1", "NoNewPrivs: 0"),
                Role::Browser,
                false,
                1
            )
            .is_err()
        );
    }
}
