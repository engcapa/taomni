//! Private Linux actor launcher. The only remote peer is the socket mounted
//! by Core inside this dispatch's otherwise isolated network namespace.
//! No provider key, destination, proxy selection or filesystem argument
//! passes through this entry point.
use sha2::{Digest, Sha256};
use std::{
    io::{self, Read},
    net::{Ipv4Addr, Shutdown, TcpListener, TcpStream},
    os::unix::{fs::FileTypeExt, net::UnixStream},
    path::Path,
    process::{Command, ExitCode},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::Duration,
};

const SOCKET: &str = "/run/taomni/model.sock";
const EXECUTABLE: &str = "/run/taomni/provider";
const MAX_CONNECTIONS: usize = 4;
const MAX_INPUT: u64 = 640 * 1024;
const MAX_OUTPUT: u64 = 9 * 1024 * 1024;
const IDLE: Duration = Duration::from_secs(180);

// Defence in depth. Core binds the listener only to a private, signed,
// independently admitted dispatch. This test is not an authorization token.
fn loopback_only(interfaces: &str) -> bool {
    let mut rows = interfaces.lines().skip(2);
    rows.next()
        .and_then(|line| line.split_once(':'))
        .is_some_and(|(name, _)| name.trim() == "lo")
        && rows.all(|line| line.trim().is_empty())
}

fn mounted() -> bool {
    std::env::var("HOME").as_deref() == Ok("/home/worker")
        && std::fs::read_to_string("/proc/net/dev").is_ok_and(|s| loopback_only(&s))
        && Path::new(SOCKET)
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        && Path::new(EXECUTABLE)
            .symlink_metadata()
            .is_ok_and(|m| m.is_file())
}

fn pipe(mut local: TcpStream) -> io::Result<()> {
    let mut host = UnixStream::connect(SOCKET)?;
    local.set_read_timeout(Some(IDLE))?;
    local.set_write_timeout(Some(IDLE))?;
    host.set_read_timeout(Some(IDLE))?;
    host.set_write_timeout(Some(IDLE))?;
    let upstream = local.try_clone()?;
    let mut writer = host.try_clone()?;
    // HTTP/1 is framed, parsed and closed by Core. Never trust a header or
    // request target from the loopback client. Each socket serves one request.
    let input = thread::Builder::new().spawn(move || {
        let _ = io::copy(&mut upstream.take(MAX_INPUT), &mut writer);
        let _ = writer.shutdown(Shutdown::Write);
    })?;
    let result = io::copy(&mut (&mut host).take(MAX_OUTPUT), &mut local);
    let _ = local.shutdown(Shutdown::Both);
    let _ = host.shutdown(Shutdown::Both);
    let _ = input.join();
    result.map(|_| ())
}

struct Connection(Arc<AtomicUsize>);
impl Connection {
    fn acquire(count: &Arc<AtomicUsize>) -> Option<Self> {
        count
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < MAX_CONNECTIONS).then_some(n + 1)
            })
            .ok()
            .map(|_| Self(count.clone()))
    }
}
impl Drop for Connection {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn accept(listener: TcpListener) {
    let count = Arc::new(AtomicUsize::new(0));
    while let Ok((stream, peer)) = listener.accept() {
        if !peer.ip().is_loopback() {
            continue;
        }
        let Some(connection) = Connection::acquire(&count) else {
            continue;
        };
        let _ = thread::Builder::new().spawn(move || {
            let _permit = connection;
            let _ = pipe(stream);
        });
    }
}

fn command(provider: &str, port: u16, args: &[String]) -> Option<Command> {
    if port == 0 || args.is_empty() {
        return None;
    }
    let mut cmd = Command::new(EXECUTABLE);
    match provider {
        "claude-code" => {
            cmd.env("ANTHROPIC_BASE_URL", format!("http://127.0.0.1:{port}"))
                // Nonsecret placeholder. The broker discards local auth.
                .env("ANTHROPIC_AUTH_TOKEN", "taomni-local")
                .env("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1")
                .env("DISABLE_AUTOUPDATER", "1");
        }
        _ => return None,
    }
    for key in [
        "HTTPS_PROXY",
        "HTTP_PROXY",
        "ALL_PROXY",
        "ANTHROPIC_API_KEY",
        "OPENAI_API_KEY",
    ] {
        cmd.env_remove(key);
    }
    cmd.env("NO_PROXY", "127.0.0.1,localhost").args(args);
    Some(cmd)
}

fn worker_arguments(model: &str, limit: &str, args: &[String]) -> Option<Vec<String>> {
    let budget = limit.parse::<u64>().ok()?;
    if !model.starts_with("claude-")
        || model.len() > 96
        || !(1..=65536).contains(&budget)
        || !model
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        || args.is_empty()
        || args.iter().any(|s| s.starts_with("--model="))
    {
        return None;
    }
    let selected = args
        .iter()
        .enumerate()
        .filter(|(_, v)| v.as_str() == "--model")
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    match selected.as_slice() {
        [] => Some(
            args.iter()
                .cloned()
                .chain(["--model".into(), model.to_owned()])
                .collect(),
        ),
        [idx] if args.get(idx + 1).is_some_and(|s| s == model) => Some(args.to_owned()),
        _ => None,
    }
}

fn verified_worker(expected: &str) -> bool {
    let Ok(mut file) = std::fs::File::open(EXECUTABLE) else {
        return false;
    };
    let mut hash = Sha256::new();
    let mut buf = [0u8; 65536];
    loop {
        match file.read(&mut buf) {
            Ok(0) => return hex::encode(hash.finalize()) == expected,
            Ok(n) => hash.update(&buf[..n]),
            Err(_) => return false,
        }
    }
}

pub(super) fn run(args: &[String]) -> ExitCode {
    let fail = ExitCode::from(5);
    let [provider, model, limit, expected, args @ ..] = args else {
        return fail;
    };
    let Some(args) = worker_arguments(model, limit, args) else {
        return fail;
    };
    if !mounted() || !verified_worker(expected) {
        return fail;
    }
    let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)) else {
        return fail;
    };
    let Ok(endpoint) = listener.local_addr() else {
        return fail;
    };
    let Some(mut worker) = command(provider, endpoint.port(), &args) else {
        return fail;
    };
    worker.env("CLAUDE_CODE_MAX_OUTPUT_TOKENS", limit).args([
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--tools",
        "Read,Glob,Grep",
    ]);
    if thread::Builder::new()
        .spawn(move || accept(listener))
        .is_err()
    {
        return fail;
    }
    match worker
        .status()
        .ok()
        .and_then(|s| s.code())
        .and_then(|n| u8::try_from(n).ok())
    {
        Some(code) => ExitCode::from(code),
        None => fail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r98_bridge_only_accepts_the_mounted_program_and_private_loopback() {
        assert!(!loopback_only(""));
        assert!(loopback_only("headers\nheaders\n    lo: 0 0\n"));
        assert!(!loopback_only("headers\nheaders\n lo: 0 0\n eth0: 0 0\n"));
        assert!(!loopback_only("headers\nheaders\n eth0: 0 0\n"));
        let args = vec!["--print".to_owned()];
        assert!(command("claude-code", 0, &args).is_none());
        assert!(command("/bin/sh", 1234, &args).is_none());
        assert_eq!(
            worker_arguments("claude-demo", "128", &args).unwrap(),
            vec!["--print", "--model", "claude-demo"]
        );
        assert!(
            worker_arguments("claude-demo", "128", &["--model".into(), "other".into()]).is_none()
        );
        assert!(worker_arguments("claude-demo", "0", &args).is_none());
        let cmd = command("claude-code", 1234, &args).unwrap();
        assert_eq!(cmd.get_program(), EXECUTABLE);
        assert_eq!(cmd.get_args().count(), 1);
        let env = cmd.get_envs().collect::<std::collections::HashMap<_, _>>();
        assert_eq!(
            env[std::ffi::OsStr::new("ANTHROPIC_BASE_URL")].unwrap(),
            "http://127.0.0.1:1234"
        );
        assert!(env[std::ffi::OsStr::new("ANTHROPIC_API_KEY")].is_none());
        let count = Arc::new(AtomicUsize::new(0));
        let mut guards = (0..MAX_CONNECTIONS)
            .map(|_| Connection::acquire(&count).unwrap())
            .collect::<Vec<_>>();
        assert!(Connection::acquire(&count).is_none());
        guards.pop();
        assert!(Connection::acquire(&count).is_some());
    }
}
