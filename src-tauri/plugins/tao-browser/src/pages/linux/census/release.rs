//! The public CEF 158 SDK uses Chromium's stock zygote. It has neither the
//! private service listener nor the namespace SDK's challenge ABI. Validate
//! the stock process tree independently of the authenticated TAP policy.
//! No failure of a challenge can select this launch path.
use super::{Role, classify, credentials, field, gap, list, ns, number, refused};
use std::{collections::BTreeMap, fs, io, path::Path};

#[derive(Clone, Copy)]
struct Node {
    role: Role,
    user: u64,
    net: u64,
    pid: u64,
}

pub(super) enum Record {
    Verified,
    WorkerClone,
}

#[derive(Default)]
pub(super) struct Tree {
    native: bool,
    graphics: bool,
    nodes: BTreeMap<u32, Node>,
    reaper: Option<u32>,
    worker: Option<u32>,
}

// The lab user namespace can hide a host root owner. Only the local
// stock comparison may use the independently compiled device snapshot.
fn render_owner(uid: u32, key: impl FnOnce() -> String) -> bool {
    #[cfg(all(
        feature = "linux-stock-comparison",
        not(any(
            feature = "posix-cef-release",
            feature = "linux-namespace-comparison",
            feature = "posix-cef-relay-control"
        ))
    ))]
    let proof = option_env!("TAOMNI_LOCAL_DRM");
    #[cfg(not(all(
        feature = "linux-stock-comparison",
        not(any(
            feature = "posix-cef-release",
            feature = "linux-namespace-comparison",
            feature = "posix-cef-relay-control"
        ))
    )))]
    let proof: Option<&str> = None;
    uid == 0
        || (uid == 65534 && proof.is_some_and(|expected| !expected.is_empty() && key() == expected))
}

fn render_node() -> bool {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    (128..192).any(|index| {
        let path = format!("/dev/dri/renderD{index}");
        let Ok(node) = fs::symlink_metadata(&path) else {
            return false;
        };
        let Ok(path) = std::ffi::CString::new(path) else {
            return false;
        };
        let owned = render_owner(node.uid(), || {
            let ns = i128::from(node.ctime()) * 1_000_000_000 + i128::from(node.ctime_nsec());
            format!(
                "{}:{}:{}:{}:{ns}",
                node.dev(),
                node.ino(),
                node.rdev(),
                node.mode()
            )
        });
        node.file_type().is_char_device()
            && owned
            && libc::major(node.rdev()) == 226
            && libc::minor(node.rdev()) == index
            // SAFETY: path owns this NUL-terminated string through access.
            && unsafe { libc::access(path.as_ptr(), libc::R_OK | libc::W_OK) == 0 }
    })
}

const RELAY_DNS: &str = "--host-resolver-rules=EXCLUDE 10.0.2.2, MAP * ~NOTFOUND";
const RELAY_UDP: &str = "--force-webrtc-ip-handling-policy=disable_non_proxied_udp";

// Chromium copies some browser switches to service command lines and
// rewrites argv for display. Recognize the exact restrictions in either
// representation. No alternate resolver, native-transport opt-in, proxy
// bypass or duplicate is accepted. Delegate all other checks unchanged.
fn fixed_switches<'a>(mut fields: &'a [&'a str]) -> io::Result<Vec<&'a str>> {
    let mut rest = Vec::new();
    let mut seen = [false; 5];
    while let Some((&value, next)) = fields.split_first() {
        let mut width = 1;
        let split = [
            "--host-resolver-rules=EXCLUDE",
            "10.0.2.2,",
            "MAP",
            "*",
            "~NOTFOUND",
        ];
        let index = if value == RELAY_DNS {
            0
        } else if fields.starts_with(&split) {
            width = split.len();
            0
        } else if value == RELAY_UDP {
            1
        } else if value == "--disable-quic" {
            2
        } else if value == "--use-gl=disabled" {
            rest.push(value);
            3
        } else if value == "--gpu-sandbox-failures-fatal=yes" {
            rest.push(value);
            4
        } else {
            if [
                "--tao-native-transport",
                "--proxy-",
                "--no-proxy-server",
                "--enable-quic",
                "--use-angle",
                "--disable-gpu-sandbox",
                "--ignore-gpu-blocklist",
                "--ignore-gpu-blacklist",
                "--use-gpu-in-tests",
                "--gpu-sandbox-failures-fatal",
                "--use-gl",
            ]
            .iter()
            .any(|key| value.starts_with(key))
            {
                return Err(gap("browser-release-switch"));
            }
            rest.push(value);
            fields = next;
            continue;
        };
        if std::mem::replace(&mut seen[index], true) {
            return Err(gap("browser-release-duplicate-switch"));
        }
        fields = &fields[width..];
    }
    Ok(rest)
}

impl Tree {
    pub fn new(restricted: bool) -> Self {
        Self {
            native: !restricted,
            graphics: !restricted && render_node(),
            ..Self::default()
        }
    }

    pub fn classify(&self, parent: u32, fields: &[&str]) -> io::Result<Role> {
        let owner = self.nodes.get(&parent).ok_or_else(refused)?.role;
        if let Role::Child(tag @ (b'g' | b'n' | b'a' | b'v')) = owner {
            if fields == ["--type=broker"]
                || tag == b'g' && fields == ["--type=gpu-process-broker"]
                || tag != b'g' && fields == ["--type=utility-broker"]
            {
                return Ok(Role::Broker(tag));
            }
            return Err(gap("browser-release-broker-role"));
        }
        let mut native = fields.to_vec();
        if self.native {
            if native.iter().any(|arg| {
                arg.starts_with("--host-resolver-rules")
                    || arg.starts_with("--force-webrtc-ip-handling-policy")
                    || arg.starts_with("--disable-quic")
            }) {
                return Err(gap("browser-native-transport-override"));
            }
            // Only the signed browser marks renderers. The resolver override
            // was already validated as an exact network-service-only mapping.
            if let Some(at) = native.iter().position(|s| *s == "--tao-native-transport") {
                native.remove(at);
                if classify(&native, false)? != Role::Child(b'r') {
                    return Err(gap("browser-native-transport-owner"));
                }
            } else if native.contains(&"--type=renderer") {
                return Err(gap("browser-unmarked-native-renderer"));
            }
        }
        // Match the exact EGL pair on a desktop GPU. Remove it before
        // checking the ordinary deny-list so duplicates still fail.
        let accelerated = self.graphics && self.native && native.contains(&"--use-gl=angle");
        if accelerated {
            for switch in ["--use-gl=angle", "--use-angle=gl-egl"] {
                let at = native
                    .iter()
                    .position(|arg| *arg == switch)
                    .ok_or_else(|| gap("browser-release-gpu-mode"))?;
                native.remove(at);
            }
        }
        let args = fixed_switches(&native)?;
        let role = classify(&args, false)?;
        let software = args.contains(&"--use-gl=disabled");
        // The stock launcher also copies the exact GL pair to NetworkService
        // and StorageService. Their own sandbox and topology must still match.
        // Neither can satisfy the separate mandatory GPU process proof.
        if accelerated && (software || !matches!(role, Role::Child(b'g' | b'n' | b's')))
            || role == Role::Child(b'g') && !software && !accelerated
        {
            return Err(gap("browser-release-gpu-mode"));
        }
        Ok(role)
    }

    fn worker_child(&self, parent: u32, owner: Node, node: Node, init: bool) -> bool {
        self.worker == Some(parent)
            && owner.role == Role::Child(b'z')
            && owner.user == node.user
            && owner.net == node.net
            && owner.pid != node.pid
            && init
            && self.nodes.values().all(|n| n.pid != node.pid)
    }

    pub fn record(
        &mut self,
        entry: &Path,
        pid: u32,
        parent: u32,
        role: Role,
        pids: &[u32],
    ) -> io::Result<Record> {
        let node = Node {
            role,
            user: ns(entry, "user")?,
            net: ns(entry, "net")?,
            pid: ns(entry, "pid")?,
        };
        let init = pids.last() == Some(&1);
        let single = || -> io::Result<bool> { Ok(fs::read_dir(entry.join("task"))?.count() == 1) };
        let valid = if let Some(owner) = self.nodes.get(&parent) {
            let same_user = owner.user == node.user;
            let same_net = owner.net == node.net;
            let same_pid = owner.pid == node.pid;
            match (owner.role, role) {
                (Role::Guard, Role::Init) => same_user && same_net && !same_pid && init,
                (Role::Init, Role::Browser) => same_user && same_net && same_pid,
                (Role::Browser, Role::Child(b'z')) => {
                    !same_user
                        && !same_net
                        && !same_pid
                        && init
                        && single()?
                        && self.reaper.replace(pid).is_none()
                }
                (Role::Child(b'z'), Role::Child(b'z')) => {
                    // clone(CLONE_NEWPID) precedes the renderer's argv rewrite.
                    // Never insert it as another zygote or as a renderer.
                    if self.worker_child(parent, *owner, node, init) && single()? {
                        return Ok(Record::WorkerClone);
                    }
                    self.reaper == Some(parent)
                        && same_user
                        && same_net
                        && same_pid
                        && !init
                        && single()?
                        && self.worker.replace(pid).is_none()
                }
                (Role::Child(b'z'), Role::Child(b'r' | b's' | b'v')) => {
                    self.worker_child(parent, *owner, node, init)
                }
                // Stock GPU / NetworkService are direct exec children with
                // their own syscall policies. Chromium can rebuild the user
                // namespace in its pre-sandbox hook, never the network or PID
                // scope containing the authenticated packet gate.
                (Role::Browser, Role::Child(b'n' | b'g' | b'a')) => same_net && same_pid && !init,
                (Role::Child(tag), Role::Broker(owned)) if tag == owned => {
                    same_net
                        && same_pid
                        && !init
                        && single()?
                        && self.nodes.values().all(|n| n.role != role)
                }
                _ => false,
            }
        } else {
            self.nodes.is_empty() && role == Role::Guard
        };
        if !valid || self.nodes.insert(pid, node).is_some() {
            return Err(gap("browser-release-process-topology"));
        }
        Ok(Record::Verified)
    }

    pub fn credentials(&self, pid: u32, status: &str, floor: u32) -> io::Result<()> {
        let node = self.nodes.get(&pid).ok_or_else(refused)?;
        match node.role {
            Role::Child(b'z') => zygote(status, floor, self.worker == Some(pid)),
            // The broker is forked before the service installs its own BPF.
            // Chromium installs a separate BrokerProcessPolicy in the child.
            Role::Broker(tag) => credentials(status, Role::Child(tag), false, floor),
            // The video service also came from the filtered zygote.
            Role::Child(b'v') => credentials(status, Role::Child(b's'), false, floor),
            role => credentials(status, role, false, floor),
        }
    }

    pub fn complete(&self) -> io::Result<()> {
        for (role, count) in [
            (Role::Guard, 1),
            (Role::Init, 1),
            (Role::Browser, 1),
            (Role::Child(b'z'), 2),
            (Role::Child(b'n'), 1),
            (Role::Child(b'g'), 1),
            (Role::Broker(b'n'), 1),
            (Role::Broker(b'g'), 1),
        ] {
            if self.nodes.values().filter(|n| n.role == role).count() != count {
                return Err(gap("browser-release-incomplete-tree"));
            }
        }
        Ok(())
    }
}

pub(super) fn unprivileged_clone(status: &str, floor: u32) -> io::Result<()> {
    zygote(status, floor, false)
}

fn zygote(status: &str, floor: u32, worker: bool) -> io::Result<()> {
    // The stock launcher keeps exactly CAP_SYS_ADMIN in its *nested* user
    // namespace to clone each renderer into a new PID namespace. Only the
    // single-threaded worker below the private reaper may retain this bit.
    // The reaper, all rendered code and other children must have zero caps.
    // Both zygotes inherit our syscall filter blocking mounts, setns, exec,
    // non-Unix socket creation and arbitrary namespace creation. Never claim
    // an independent Chromium zygote BPF or a namespace-SDK receipt here.
    let cap = |name| u64::from_str_radix(field(status, name)?, 16).map_err(|_| refused());
    let permitted = cap("CapPrm")?;
    if list(field(status, "Uid")?)? != [unsafe { libc::getuid() }; 4]
        || list(field(status, "Gid")?)? != [unsafe { libc::getgid() }; 4]
        || field(status, "NoNewPrivs")? != "1"
        || cap("CapInh")? != 0
        || cap("CapAmb")? != 0
        || cap("CapEff")? != permitted
        || permitted != 0 && !(worker && permitted == 1 << 21)
        || field(status, "Seccomp")? != "2"
        || number(field(status, "Seccomp_filters")?)? != floor + 1
    {
        return Err(gap("browser-release-zygote-policy"));
    }
    Ok(())
}

#[cfg(test)]
mod render_node_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_are_confined_to_the_private_fork_worker() {
        let uid = unsafe { libc::getuid() };
        let gid = unsafe { libc::getgid() };
        let data = format!(
            "Uid: {uid} {uid} {uid} {uid}\nGid: {gid} {gid} {gid} {gid}\nNoNewPrivs: 1\nCapInh: 0\nCapPrm: 200000\nCapEff: 200000\nCapAmb: 0\nCapBnd: 0\nSeccomp: 2\nSeccomp_filters: 3"
        );
        assert!(zygote(&data, 2, true).is_ok());
        assert!(zygote(&data, 2, false).is_err());
        assert!(zygote(&data.replace("200000", "0"), 2, false).is_ok());
        assert!(zygote(&data, 3, true).is_err());
        assert!(zygote(&data.replace("200000", "200001"), 2, true).is_err());
        assert!(zygote(&data.replace("NoNewPrivs: 1", "NoNewPrivs: 0"), 2, true).is_err());
        assert!(credentials(&data, Role::Child(b'r'), false, 0).is_err());
        assert!(credentials(&data, Role::Child(b'z'), false, 0).is_err());
    }

    #[test]
    fn both_services_and_their_sandboxed_brokers_must_be_present_once() {
        let mut tree = Tree::default();
        let node = |role| Node {
            role,
            user: 1,
            net: 2,
            pid: 3,
        };
        for (id, role) in [
            (1, Role::Guard),
            (2, Role::Init),
            (3, Role::Browser),
            (4, Role::Child(b'z')),
            (5, Role::Child(b'z')),
            (6, Role::Child(b'g')),
            (7, Role::Child(b'n')),
            (8, Role::Broker(b'g')),
        ] {
            tree.nodes.insert(id, node(role));
        }
        assert!(tree.complete().is_err());
        let broker = ["--type=broker"];
        assert!(tree.classify(3, &broker).is_err());
        assert!(tree.classify(6, &["--type=utility-broker"]).is_err());
        assert!(tree.classify(7, &["--type=gpu-process-broker"]).is_err());
        assert!(
            tree.classify(7, &["--type=broker", "--no-sandbox"])
                .is_err()
        );
        let role = tree.classify(7, &broker).unwrap();
        assert_eq!(role, Role::Broker(b'n'));
        tree.nodes.insert(9, node(role));
        assert!(tree.complete().is_ok());
        tree.nodes.insert(10, node(role));
        assert!(tree.complete().is_err());
        let gpu = [
            "--type=gpu-process",
            "--gpu-sandbox-failures-fatal=yes",
            "--use-gl=disabled",
        ];
        assert_eq!(tree.classify(3, &gpu).unwrap(), Role::Child(b'g'));
        assert!(tree.classify(3, &gpu[..2]).is_err());
        assert!(tree.classify(3, &[gpu[0], gpu[2]]).is_err());
    }

    #[test]
    fn native_policy_requires_an_exact_renderer_marker_and_no_relay_overrides() {
        let mut tree = Tree::new(false);
        tree.nodes.insert(
            1,
            Node {
                role: Role::Browser,
                user: 1,
                net: 2,
                pid: 3,
            },
        );
        let renderer = "--type=renderer";
        let native = "--tao-native-transport";
        assert_eq!(
            tree.classify(1, &[renderer, native]).unwrap(),
            Role::Child(b'r')
        );
        for extra in [
            native,
            "--disable-quic",
            RELAY_UDP,
            RELAY_DNS,
            "--proxy-server=example",
        ] {
            assert!(tree.classify(1, &[renderer, native, extra]).is_err());
        }
        assert!(tree.classify(1, &[renderer]).is_err());
        assert!(tree.classify(1, &[native]).is_err());
        assert!(tree.classify(1, &["--type=zygote", native]).is_err());
        tree.native = false;
        assert!(tree.classify(1, &[renderer, native]).is_err());
    }

    #[test]
    fn fixed_egress_switches_cannot_authorize_a_native_transport_or_a_second_mapping() {
        let filtered =
            |args: &[&str]| -> io::Result<Role> { classify(&fixed_switches(args)?, false) };
        let process = "--type=renderer";
        assert_eq!(
            filtered(&[process, RELAY_DNS, RELAY_UDP, "--disable-quic"]).unwrap(),
            Role::Child(b'r')
        );
        let split = RELAY_DNS
            .split_ascii_whitespace()
            .chain([process])
            .collect::<Vec<_>>();
        assert_eq!(filtered(&split).unwrap(), Role::Child(b'r'));
        for duplicated in [
            "--disable-quic",
            "--use-gl=disabled",
            "--gpu-sandbox-failures-fatal=yes",
            RELAY_UDP,
        ] {
            assert!(filtered(&[process, duplicated, duplicated]).is_err());
        }
        for extra in [
            "--no-sandbox",
            "--tao-native-transport",
            "--proxy-bypass-list=*",
            "--host-resolver-rules=MAP * 127.0.0.1",
            "--disable-gpu-sandbox",
            "--no-proxy-server",
            "--force-webrtc-ip-handling-policy=default",
            RELAY_DNS,
        ] {
            assert!(filtered(&[process, RELAY_DNS, extra]).is_err());
        }
    }
}

#[cfg(test)]
mod fork_tests;
