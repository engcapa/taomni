//! Read the real tree, not just child-launch announcements. Pin each process
//! by start time. A nested user namespace alone cannot satisfy capability or
//! seccomp checks, and our entry filter never counts as Chromium's policy.
mod proof;
mod release;
mod renderer_exit;
mod retirement;
mod topology;

use super::{IMAGE, NAMESPACE_SDK, refused};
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
    Keeper(u8),
    Broker(u8),
}

// This is the only network-service mapping emitted by engine.cc. Never
// authorize an arbitrary resolver string, a browser-wide override or a
// mapping in a proxy, diagnostic or negative-control process.
const HOST_LOOPBACK: &str = concat!(
    "--host-resolver-rules=MAP localhost 10.0.2.2,MAP localhost. 10.0.2.2,MAP *.localhost 10.0.2.2,",
    "MAP *.localhost. 10.0.2.2,MAP 127.0.0.1 10.0.2.2,MAP ::1 [fd00::2],",
    "MAP ::ffff:7f00:1 10.0.2.2"
);

fn title_arguments(raw: &str) -> Vec<&str> {
    if let Some((before, after)) = raw.split_once(HOST_LOOPBACK)
        && (before.is_empty() || before.ends_with(' '))
        && (after.is_empty() || after.starts_with(" --"))
    {
        return before
            .split_ascii_whitespace()
            .chain([HOST_LOOPBACK])
            .chain(after.split_ascii_whitespace())
            .collect();
    }
    raw.split_ascii_whitespace().collect()
}

fn arguments<'a>(args: &'a [u8], image: &str) -> io::Result<Vec<&'a str>> {
    if args.is_empty() || args.len() > 128 * 1024 || image.is_empty() {
        return Err(refused());
    }
    let cmd = std::str::from_utf8(args)
        .map_err(|_| refused())?
        .trim_end_matches('\0');
    let rest = cmd
        .strip_prefix(image)
        .ok_or_else(|| gap("browser-child-program"))?;
    // Chromium rewrites the process title as one string. Accept only the
    // exact signed path and a single representation. The path can contain
    // spaces, so never guess the executable by splitting at the first space.
    let fields: Vec<_> = if rest.is_empty() {
        Vec::new()
    } else if let Some(raw) = rest.strip_prefix('\0') {
        raw.split('\0').collect()
    } else if let Some(raw) = rest.strip_prefix(' ') {
        title_arguments(raw)
    } else {
        return Err(refused());
    };
    if fields.len() > 1024
        || fields
            .iter()
            .any(|s| s.is_empty() || s.chars().any(char::is_control))
    {
        return Err(refused());
    }
    Ok(fields)
}

// CHILD_ALLOW_SELF deliberately execs /proc/self/exe to prevent an
// update from replacing the child image. Resolve that specific argv[0]
// in the observed process, never in this observer. A rewritten title,
// another alias, or a different process image cannot claim this form.
fn program<'a>(
    args: &[u8],
    entry: &Path,
    image: &'a str,
    binary: &fs::Metadata,
) -> io::Result<&'a str> {
    let exe = entry.join("exe");
    same_image(&exe, binary)?;
    if fs::read_link(exe)? != Path::new(image) {
        return Err(gap("browser-image-changed"));
    }
    if args.starts_with(b"/proc/self/exe\0--type=") {
        Ok("/proc/self/exe")
    } else {
        Ok(image)
    }
}

fn take_loopback_mapping(fields: &mut Vec<&str>, direct: bool) -> io::Result<()> {
    if let Some(at) = fields.iter().position(|s| *s == HOST_LOOPBACK) {
        if !direct {
            return Err(gap("browser-unsafe-child-switch"));
        }
        fields.remove(at);
        if classify(fields, false)? != Role::Child(b'n') {
            return Err(gap("browser-unexpected-resolver-owner"));
        }
    }
    Ok(())
}

fn classify(fields: &[&str], diagnostic: bool) -> io::Result<Role> {
    let mut role = None;
    let mut subtype = None;
    let mut sandbox = None;
    let mut disabled = false;
    let mut direct_exec = false;
    let mut fatal = false;
    for &s in fields {
        if s == "--" || s.starts_with('-') && !s.starts_with("--") {
            return Err(gap("browser-ambiguous-switch"));
        }
        if s == "--no-sandbox" && !disabled {
            disabled = true;
            continue;
        }
        if s == "--no-zygote" && !direct_exec && diagnostic {
            direct_exec = true;
            continue;
        }
        if [
            "--disable-gpu-sandbox",
            "--single-process",
            "--in-process-gpu",
            "--ignore-certificate-errors",
            "--no-zygote",
            "--disable-namespace-sandbox",
            "--disable-seccomp-filter-sandbox",
            "--no-sandbox",
            "--remote-debugging",
            "--disable-web-security",
            "--enable-media-stream",
            "--force-webrtc-ip-handling-policy",
            "--disable-quic",
            "--host-resolver-rules",
            "--allow-sandbox-debugging",
            "--enable-unsafe-swiftshader",
            "--allow-insecure-localhost",
            "--disable-landlock-sandbox",
            "--use-fake-ui-for-media-stream",
            "--auto-accept-camera-and-microphone-capture",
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
    if role.is_none() && subtype.is_none() && sandbox.is_none() && !disabled && !direct_exec {
        return Ok(Role::Browser);
    }
    if diagnostic != disabled {
        return Err(gap("browser-sandbox-mode-mismatch"));
    }
    let tag = match (role, subtype, sandbox) {
        (Some("renderer"), None, None) => b'r',
        (Some("gpu-process"), None, None) if diagnostic || fatal => b'g',
        (Some("zygote"), None, None) if !diagnostic => b'z',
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
    if NAMESPACE_SDK && field(text, "CapBnd")?.bytes().any(|b| b != b'0') {
        return Err(gap("browser-remaining-capability-bound"));
    }
    if matches!(role, Role::Broker(_) | Role::Keeper(_)) {
        let expected = floor
            + if matches!(role, Role::Keeper(_)) {
                1
            } else {
                2
            };
        if field(text, "Seccomp")? != "2" || number(field(text, "Seccomp_filters")?)? < expected {
            return Err(gap("browser-service-guard-filter"));
        }
    }
    if let Role::Child(tag) = role {
        let count = number(field(text, "Seccomp_filters")?)?;
        if diagnostic {
            if count != floor {
                return Err(gap("browser-diagnostic-seccomp-mismatch"));
            }
        } else {
            let inherited = match tag {
                b'z' => 1,
                b'r' | b's' if NAMESPACE_SDK => 2,
                b'r' | b's' => 1,
                _ => 0,
            };
            if field(text, "Seccomp")? != "2" || count <= floor + inherited {
                if tag == b'z' {
                    return Err(gap("browser-zygote-seccomp-unverified"));
                }
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "browser-child-seccomp-unverified",
                ));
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
    image: String,
    evidence: proof::Evidence,
    library: PathBuf,
    diagnostic: bool,
    direct: bool,
    vendor: bool,
    restricted: bool,
    floor: u32,
    intent: BTreeMap<u8, u32>,
    observed: BTreeMap<(u32, u64), Role>,
    renderers: BTreeMap<(u32, u64), renderer_exit::Renderer>,
    critical: BTreeSet<(u32, u64)>,
    ready: bool,
    network_pid: Option<u32>,
}

impl Census {
    pub fn new(
        pid: u32,
        base: &Path,
        diagnostic: bool,
        direct: bool,
        vendor: bool,
        restricted: bool,
    ) -> io::Result<Self> {
        if vendor && (!super::STOCK || NAMESPACE_SDK || diagnostic)
            || restricted && (diagnostic || direct)
        {
            return Err(refused());
        }
        let entry = PathBuf::from(format!("/proc/{pid}"));
        let status = fs::read_to_string("/proc/self/status")?;
        Ok(Self {
            owner: pid,
            created: start(&entry)?,
            binary: base.join(IMAGE).metadata()?,
            image: base.join(IMAGE).to_str().ok_or_else(refused)?.to_owned(),
            evidence: proof::Evidence::default(),
            library: base.join("libcef.so"),
            diagnostic,
            direct: direct && !diagnostic,
            vendor,
            restricted,
            floor: number(field(&status, "Seccomp_filters")?)?,
            intent: BTreeMap::new(),
            observed: BTreeMap::new(),
            renderers: BTreeMap::new(),
            critical: BTreeSet::new(),
            ready: false,
            network_pid: None,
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
    fn pin_renderers(&self) -> bool {
        self.vendor || (NAMESPACE_SDK && !self.diagnostic)
    }
    fn sample(&mut self, retiring: bool) -> io::Result<()> {
        self.owner()?;
        let parent = Path::new("/proc/self");
        let mut todo = VecDeque::from([(self.owner, std::process::id(), Role::Guard)]);
        let mut seen = BTreeSet::new();
        let mut topology = topology::Tree::default();
        let mut vendor = self.vendor.then(|| release::Tree::new(self.restricted));
        let mut critical = BTreeSet::new();
        let mut roles = BTreeSet::new();
        let mut checked = BTreeMap::new();
        let mut pinned = BTreeMap::new();
        let mut renderer = false;
        while let Some((pid, ppid, expected)) = todo.pop_front() {
            if seen.len() >= 256 || !seen.insert(pid) {
                return Err(refused());
            }
            let entry = PathBuf::from(format!("/proc/{pid}"));
            let stamp = start(&entry)?;
            let status = fs::read_to_string(entry.join("status"))?;
            if number(field(&status, "PPid")?)? != ppid {
                return Err(gap("browser-process-parent-mismatch"));
            }
            if number(field(&status, "Tgid")?)? != pid {
                return Err(gap("browser-process-leader-mismatch"));
            }
            if field(&status, "State")?.starts_with(['Z', 'X']) {
                // A document swap may leave a reaped-later renderer under
                // its zygote even while other pages are running. Only the
                // original pidfd and a clean, threadless exit can prove it.
                if (retiring || self.ready)
                    && self.pin_renderers()
                    && field(&status, "State")?.starts_with('Z')
                    && self.observed.get(&(pid, stamp)) == Some(&Role::Child(b'r'))
                {
                    let renderer = self.renderers.get(&(pid, stamp)).ok_or_else(refused)?;
                    renderer.confirm(&entry, pid, stamp, ppid)?;
                    continue;
                }
                // A reaped thread may disappear between two /proc reads.
                // Only a previously authenticated disposable child may retire.
                if matches!(
                    self.observed.get(&(pid, stamp)),
                    Some(Role::Child(b'r' | b'a' | b'v' | b's'))
                ) {
                    return Err(io::ErrorKind::NotFound.into());
                }
                return Err(gap(if self.observed.contains_key(&(pid, stamp)) {
                    "browser-critical-process-exit"
                } else {
                    "browser-unverified-process-exit"
                }));
            }
            let pids = list(field(&status, "NSpid")?)?;
            let role = match expected {
                Role::Guard => Role::Guard,
                Role::Init if pids.last() == Some(&1) => Role::Init,
                Role::Init => return Err(refused()),
                _ => {
                    let args = fs::read(entry.join("cmdline"))?;
                    let argv0 = program(&args, &entry, &self.image, &self.binary)?;
                    let mut fields = arguments(&args, argv0)?;
                    take_loopback_mapping(&mut fields, self.direct)?;
                    if let Some(tree) = &vendor {
                        tree.classify(ppid, &fields)?
                    } else {
                        topology.classify(&entry, ppid, &fields, self.diagnostic)?
                    }
                }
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
            same_image(&entry.join("exe"), &self.binary)?;
            if let Some(tree) = &mut vendor {
                tree.record(&entry, pid, ppid, role, &pids)?;
                tree.credentials(pid, &status, self.floor)?;
            } else {
                credentials(&status, role, self.diagnostic, self.floor)?;
                if self.diagnostic {
                    topology.record_diagnostic(&entry, pid, ppid, role)?;
                } else {
                    topology.record(&entry, pid, ppid, role, &pids, &status, self.floor)?;
                }
            }
            if let Role::Child(tag) = role {
                if tag == b'n' && self.network_pid.is_some_and(|service| service != pid) {
                    return Err(gap("browser-network-identity"));
                }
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
                if self.pin_renderers() && role == Role::Child(b'r') {
                    pinned.insert(
                        (pid, stamp),
                        renderer_exit::Renderer::pin(pid, ppid, &pids)?,
                    );
                }
                checked.insert((pid, stamp), role);
            }
            for task in fs::read_dir(entry.join("task"))? {
                let thread = task?.path();
                let details = fs::read_to_string(thread.join("status"))?;
                if number(field(&details, "Tgid")?)? != pid {
                    return Err(refused());
                }
                if let Some(tree) = &vendor {
                    tree.credentials(pid, &details, self.floor)?;
                } else {
                    credentials(&details, role, self.diagnostic, self.floor)?;
                }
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
        if let Some(tree) = vendor {
            tree.complete()?;
        } else if self.diagnostic {
            topology.complete_diagnostic()?;
        } else if NAMESPACE_SDK {
            topology.authenticate(&mut self.evidence)?;
        } else {
            // The vendor zygote has no independent challenge endpoint.
            // Extra seccomp filters alone cannot confer page admission.
            return Err(gap("browser-zygote-policy-unattributed"));
        }
        // Never count a half-read process or a tree whose thread credentials,
        // namespace topology or independent challenge failed authentication.
        self.critical = critical;
        self.renderers.retain(|(pid, _), _| seen.contains(pid));
        self.renderers.extend(pinned);
        self.observed.extend(checked);
        self.reconcile()
    }

    pub fn establish(&mut self, network_pid: Option<u32>) -> io::Result<()> {
        if network_pid.is_some() != (super::NAMESPACE_SDK && !self.diagnostic) {
            return Err(gap("browser-network-handoff"));
        }
        self.network_pid = network_pid;
        let until = Instant::now() + Duration::from_secs(4);
        loop {
            match self.sample(false) {
                Ok(()) => break,
                Err(e) if Instant::now() >= until => return Err(e),
                Err(_) => thread::sleep(Duration::from_millis(20)),
            }
        }
        self.ready = true;
        Ok(())
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn audit(&mut self) -> io::Result<()> {
        if !self.ready {
            return Err(refused());
        }
        self.sample(false)
    }
    pub fn audit_retiring(&mut self) -> io::Result<()> {
        if !self.ready {
            return Err(refused());
        }
        self.sample(true)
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
        if !self.ready || self.diagnostic != (closed == 0) {
            return Err(refused());
        }
        self.reconcile()
    }
    fn reconcile(&self) -> io::Result<()> {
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

    fn classify(raw: &[u8], diagnostic: bool) -> io::Result<Role> {
        super::classify(&arguments(raw, "cef")?, diagnostic)
    }

    #[test]
    fn child_self_exec_requires_the_kernel_image_and_unmodified_argv() {
        let entry = Path::new("/proc/self");
        let binary = entry.join("exe").metadata().unwrap();
        let path = fs::read_link(entry.join("exe")).unwrap();
        let image = path.to_str().unwrap();
        let raw = b"/proc/self/exe\0--type=gpu-process\0--gpu-sandbox-failures-fatal=yes";
        let name = program(raw, entry, image, &binary).unwrap();
        let args = arguments(raw, name).unwrap();
        assert_eq!(super::classify(&args, false).unwrap(), Role::Child(b'g'));
        assert!(program(raw, entry, "/proc/self/exe", &binary).is_err());
        assert!(program(raw, entry, image, &entry.metadata().unwrap()).is_err());
        for altered in [
            "/proc/self/exe --type=gpu-process",
            "/proc/self/exe\0--remote-debugging-port=9222",
            "/proc/self/exe.other\0--type=gpu-process",
            "/proc/2/exe\0--type=renderer",
        ] {
            let raw = altered.as_bytes();
            let name = program(raw, entry, image, &binary).unwrap();
            assert!(arguments(raw, name).is_err());
        }
    }

    #[test]
    fn only_the_direct_network_service_can_carry_the_exact_guest_mapping() {
        let service = "--type=utility --utility-sub-type=network.mojom.NetworkService --service-sandbox-type=network";
        let check = |cmd: &str, direct| -> io::Result<Role> {
            let mut fields = arguments(cmd.as_bytes(), "cef")?;
            take_loopback_mapping(&mut fields, direct)?;
            super::classify(&fields, false)
        };
        for raw in [
            format!("cef {service} {HOST_LOOPBACK} --lang=en-US"),
            format!("cef\0{}\0{HOST_LOOPBACK}\0", service.replace(' ', "\0")),
        ] {
            assert_eq!(check(&raw, true).unwrap(), Role::Child(b'n'));
            assert!(check(&raw, false).is_err());
        }
        for raw in [
            format!("cef --type=renderer {HOST_LOOPBACK}"),
            format!("cef {service} {HOST_LOOPBACK} {HOST_LOOPBACK}"),
            format!("cef {service} {HOST_LOOPBACK},MAP * 10.0.2.2"),
            format!("cef {service} --host-resolver-rules=MAP * 10.0.2.2"),
        ] {
            assert!(check(&raw, true).is_err());
        }
    }

    #[test]
    fn rewritten_titles_do_not_hide_untrusted_switches_or_programs() {
        assert_eq!(
            classify(b"cef --type=zygote\0\0", false).unwrap(),
            Role::Child(b'z')
        );
        assert_eq!(
            arguments(b"/app dir/cef --type=renderer", "/app dir/cef").unwrap(),
            ["--type=renderer"]
        );
        for row in [
            "cef1 --type=renderer",
            "cef --type=renderer --enable-features=NetworkServiceSandbox --",
            "cef --type=renderer --enable-features=NetworkServiceSandbox -",
            "cef --type=zygote --no-zygote-sandbox",
            "cef --type=gpu-process -disable-gpu-sandbox",
            "cef --type=utility\0--service-sandbox-type=network",
            "cef --type=zygote -- --type=zygote",
        ] {
            assert!(classify(row.as_bytes(), false).is_err());
        }
    }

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
    fn direct_child_switches_require_diagnostic_mode_and_a_concrete_role() {
        for argv in [
            "cef --type=renderer --no-zygote",
            "cef --no-zygote --no-sandbox",
            "cef --type=zygote --no-sandbox",
            "cef --type=renderer --no-zygote-sandbox --no-sandbox",
            "cef --type=renderer --no-zygote=1 --no-sandbox",
            "cef --type=renderer --no-zygote --no-zygote --no-sandbox",
        ] {
            assert!(classify(argv.as_bytes(), false).is_err());
            assert!(classify(argv.as_bytes(), true).is_err());
        }
        assert_eq!(
            classify(b"cef --type=renderer --no-sandbox --no-zygote", true).unwrap(),
            Role::Child(b'r')
        );
    }
    #[test]
    fn kernel_privileges_and_inherited_policies_are_never_positive_sandbox_evidence() {
        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };
        let status = format!(
            "Uid: {uid} {uid} {uid} {uid}\nGid: {gid} {gid} {gid} {gid}\nNoNewPrivs: 1\nCapInh: 0\nCapPrm: 0\nCapEff: 0\nCapAmb: 0\nCapBnd: 0\nSeccomp: 2\nSeccomp_filters: 4"
        );
        assert!(credentials(&status, Role::Child(b'r'), false, 1).is_ok());
        assert!(credentials(&status, Role::Child(b'r'), true, 1).is_err());
        assert!(credentials(&status, Role::Child(b'z'), false, 3).is_err());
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
