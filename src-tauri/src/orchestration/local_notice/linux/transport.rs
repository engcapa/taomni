//! Use the existing GTK portal stack's zbus client on the local per-user
//! Unix socket only. Never inherit a network/session address or start a
//! service. The Tauri desktop notification plugin queues its own call and
//! discards errors, so it cannot supply this operation's receipt.
use super::{Language, Result, StatusKind, denied, receipt::Outcome};
use ashpd::zbus::{
    Connection, Message, MessageStream,
    connection::{AuthMechanism, Builder},
    message::{Flags, Type},
    zvariant::Value,
};
use futures::{FutureExt, StreamExt};
use std::{
    collections::HashMap,
    fs::symlink_metadata,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
    time::Duration,
};
use tokio::{net::UnixStream, time::timeout};

const BUS: &str = "org.freedesktop.DBus";
const DAEMON: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const DEADLINE: Duration = Duration::from_secs(3);

#[derive(Clone, PartialEq, Eq)]
struct Socket {
    uid: u32,
    runtime: (u64, u64),
    socket: (u64, u64),
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Endpoint {
    socket: Socket,
    guid: String,
    owner: String,
    pid: u32,
}

fn unique(name: &str) -> bool {
    name.len() <= 64
        && name.strip_prefix(":1.").is_some_and(|suffix| {
            !suffix.is_empty()
                && suffix.bytes().all(|b| b.is_ascii_digit())
                && (suffix == "0" || !suffix.starts_with('0'))
        })
}

fn configured(uid: u32, runtime: Option<&str>, address: Option<&str>) -> bool {
    let root = format!("/run/user/{uid}");
    uid != 0
        && runtime.is_none_or(|v| v == root)
        && address.is_none_or(|v| v == format!("unix:path={root}/bus"))
}

fn socket() -> Result<(Socket, String)> {
    // SAFETY: both functions read the current Linux process IDs only.
    let (uid, real) = unsafe { (libc::geteuid(), libc::getuid()) };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR");
    let address = std::env::var_os("DBUS_SESSION_BUS_ADDRESS");
    let runtime = runtime
        .as_deref()
        .map(|s| s.to_str().ok_or_else(denied))
        .transpose()?;
    let address = address
        .as_deref()
        .map(|s| s.to_str().ok_or_else(denied))
        .transpose()?;
    if uid != real || !configured(uid, runtime, address) {
        return Err(denied());
    }
    for base in ["/run", "/run/user"] {
        let dir = symlink_metadata(base).map_err(|_| denied())?;
        if !dir.is_dir() || dir.uid() != 0 || dir.mode() & 0o022 != 0 {
            return Err(denied());
        }
    }
    let parent = format!("/run/user/{uid}");
    let path = format!("{parent}/bus");
    let dir = symlink_metadata(Path::new(&parent)).map_err(|_| denied())?;
    let leaf = symlink_metadata(Path::new(&path)).map_err(|_| denied())?;
    if !dir.is_dir()
        || dir.uid() != uid
        || dir.mode() & 0o777 != 0o700
        || !leaf.file_type().is_socket()
        || leaf.uid() != uid
        || leaf.nlink() != 1
        || leaf.dev() != dir.dev()
    {
        return Err(denied());
    }
    Ok((
        Socket {
            uid,
            runtime: (dir.dev(), dir.ino()),
            socket: (leaf.dev(), leaf.ino()),
        },
        path,
    ))
}

async fn bus(connection: &Connection, command: &str, name: &str) -> Result<Message> {
    let reply = connection
        .call_method(
            Some(BUS),
            "/org/freedesktop/DBus",
            Some(BUS),
            command,
            &(name,),
        )
        .await
        .map_err(|_| denied())?;
    let header = reply.header();
    if reply.message_type() != Type::MethodReturn
        || reply.body().len() > 128
        || header.sender().is_none_or(|n| n.as_str() != BUS)
        || header.destination().map(|n| n.as_str()) != connection.unique_name().map(|n| n.as_str())
        || header.unix_fds().unwrap_or_default() != 0
    {
        return Err(denied());
    }
    Ok(reply)
}

struct Session {
    connection: Connection,
    endpoint: Endpoint,
}

impl Session {
    async fn open() -> Result<Self> {
        let (stamp, path) = socket()?;
        let stream = UnixStream::connect(&path).await.map_err(|_| denied())?;
        if stream.peer_cred().map_err(|_| denied())?.uid() != stamp.uid || socket()?.0 != stamp {
            return Err(denied());
        }
        let connection = Builder::unix_stream(stream)
            .auth_mechanism(AuthMechanism::External)
            .method_timeout(DEADLINE)
            .max_queued(4)
            .build()
            .await
            .map_err(|_| denied())?;
        let guid = connection.server_guid().as_str().to_owned();
        if connection.unique_name().is_none() || guid.is_empty() {
            return Err(denied());
        }
        let owner: String = bus(&connection, "GetNameOwner", DAEMON)
            .await?
            .body()
            .deserialize()
            .map_err(|_| denied())?;
        if !unique(&owner) {
            return Err(denied());
        }
        let uid: u32 = bus(&connection, "GetConnectionUnixUser", &owner)
            .await?
            .body()
            .deserialize()
            .map_err(|_| denied())?;
        let pid: u32 = bus(&connection, "GetConnectionUnixProcessID", &owner)
            .await?
            .body()
            .deserialize()
            .map_err(|_| denied())?;
        let current: String = bus(&connection, "GetNameOwner", DAEMON)
            .await?
            .body()
            .deserialize()
            .map_err(|_| denied())?;
        if current != owner || pid == 0 || uid != stamp.uid || socket()?.0 != stamp {
            return Err(denied());
        }
        Ok(Self {
            connection,
            endpoint: Endpoint {
                socket: stamp,
                guid,
                owner,
                pid,
            },
        })
    }
}

pub(super) async fn inspect() -> Result<Endpoint> {
    Ok(timeout(DEADLINE, Session::open())
        .await
        .map_err(|_| denied())??
        .endpoint)
}

fn frame(sender: &str, receiver: &str, status: StatusKind, language: Language) -> Result<Message> {
    if !unique(sender) || !unique(receiver) || sender == receiver {
        return Err(denied());
    }
    let hints = HashMap::from([
        ("transient", Value::new(true)),
        ("suppress-sound", Value::new(true)),
        ("urgency", Value::new(0u8)),
    ]);
    let payload = (
        "Taomni",
        0u32,
        "",
        "Taomni",
        language.body(status),
        Vec::<&str>::new(),
        hints,
        5000i32,
    );
    Message::method_call(PATH, "Notify")
        .and_then(|m| m.interface(DAEMON))
        .and_then(|m| m.destination(receiver))
        .and_then(|m| m.sender(sender))
        .and_then(|m| m.with_flags(Flags::NoAutoStart))
        .and_then(|m| m.build(&payload))
        .map_err(|_| denied())
}

// Only the authenticated daemon can confirm acceptance. An explicit broker
// refusal is different from a dropped, timed-out or malformed reply.
fn outcome(request: &Message, reply: &Message) -> Outcome {
    let call = request.header();
    let answer = reply.header();
    if answer.reply_serial() != Some(request.primary_header().serial_num())
        || answer.destination().map(|n| n.as_str()) != call.sender().map(|n| n.as_str())
        || answer.unix_fds().unwrap_or_default() != 0
    {
        return Outcome::Uncertain;
    }
    let from = answer.sender().map(|n| n.as_str());
    let daemon = from == call.destination().map(|n| n.as_str());
    if reply.message_type() == Type::MethodReturn
        && daemon
        && reply.body().len() == 4
        && reply.body().deserialize::<u32>().is_ok_and(|id| id > 0)
    {
        return Outcome::Accepted;
    }
    if reply.message_type() == Type::Error
        && (daemon || from == Some(BUS))
        && matches!(
            answer.error_name().map(|e| e.as_str()),
            Some(
                "org.freedesktop.DBus.Error.AccessDenied"
                    | "org.freedesktop.DBus.Error.NameHasNoOwner"
                    | "org.freedesktop.DBus.Error.ServiceUnknown"
                    | "org.freedesktop.DBus.Error.UnknownMethod"
                    | "org.freedesktop.DBus.Error.InvalidArgs"
            )
        )
    {
        return Outcome::NotAccepted;
    }
    Outcome::Uncertain
}

pub(super) struct Submission {
    connection: Connection,
    stream: MessageStream,
    request: Message,
}

impl Submission {
    pub(super) async fn open(
        endpoint: &Endpoint,
        status: StatusKind,
        language: Language,
    ) -> Result<Self> {
        let session = timeout(DEADLINE, Session::open())
            .await
            .map_err(|_| denied())??;
        if session.endpoint != *endpoint {
            return Err(denied());
        }
        let connection = session.connection;
        let request = frame(
            connection.unique_name().ok_or_else(denied)?.as_str(),
            &endpoint.owner,
            status,
            language,
        )?;
        let stream = MessageStream::from(&connection);
        Ok(Self {
            connection,
            stream,
            request,
        })
    }

    // One non-blocking enqueue attempt on the pre-authenticated private
    // connection. Drop Pending immediately. Never spawn or retry a write
    // after the final renderer / Vault / owner admission section closes.
    pub(super) fn enqueue(&self) -> bool {
        matches!(
            self.connection.send(&self.request).now_or_never(),
            Some(Ok(()))
        )
    }

    pub(super) async fn wait(mut self) -> Outcome {
        timeout(DEADLINE, async {
            for _ in 0..8 {
                let Some(Ok(message)) = self.stream.next().await else {
                    break;
                };
                if message.header().reply_serial()
                    == Some(self.request.primary_header().serial_num())
                {
                    return outcome(&self.request, &message);
                }
            }
            Outcome::Uncertain
        })
        .await
        .unwrap_or(Outcome::Uncertain)
    }
}

#[cfg(test)]
pub(super) fn fixture() -> Endpoint {
    Endpoint {
        socket: Socket {
            uid: 1000,
            runtime: (1, 2),
            socket: (1, 3),
        },
        guid: "pinned".into(),
        owner: ":1.10".into(),
        pid: 1234,
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;
