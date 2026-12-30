//! One nonpooled TDS connection for a bounded authority / columns / columns /
//! authority comparison. A dropped stream is not a server cancellation receipt.
use super::{
    Failure, Observation, Projection, Review, Scope, Target, approved,
    policy::{Check, Statement},
    prelogin::Response,
    trust::{Evidence, Root},
};
use Failure::{Permissions, Revoked, Route, Unconfirmed};
use futures::TryStreamExt;
use std::{
    io,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, ready},
    time::Duration,
};
use tiberius::{AuthMethod, Client, ColumnType, Config, EncryptionLevel, QueryItem};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::TcpStream,
    time::timeout,
};
use tokio_util::{
    compat::{Compat, TokioAsyncWriteCompatExt},
    sync::CancellationToken,
};
use tracing::instrument::WithSubscriber;
use uuid::Uuid;
type Result<T> = std::result::Result<T, Failure>;

const MAX_IN: usize = 512 * 1024;
const MAX_OUT: usize = 128 * 1024;
const MAX_WRITES: u16 = 512;

fn current(review: &Review, stop: &CancellationToken, root: &Root) -> Result<()> {
    if review.access.scope != Scope::SqlserverColumns || stop.is_cancelled() || !root.current() {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    let owner = review.owner.upgrade().ok_or(Revoked)?;
    let op = owner
        .worker_sessions
        .find(&review.access.dispatch)
        .map_err(|_| Revoked)?
        .ok_or(Revoked)?;
    if !std::ptr::eq(review, op.approval.as_ref()) || op.stop.is_cancelled() {
        return Err(Revoked);
    }
    let store = owner.store_guard().map_err(|_| Revoked)?;
    op.verify_bound_receipt(&store, false).map_err(|_| Revoked)
}

#[derive(Default)]
struct State {
    sent: AtomicBool,
    refused: AtomicBool,
    #[cfg(test)]
    query: AtomicBool,
}
impl State {
    fn stop(&self) -> Failure {
        if self.sent.load(Ordering::Acquire) {
            Unconfirmed
        } else {
            Revoked
        }
    }
    fn login_error(&self) -> Failure {
        if self.refused.load(Ordering::Acquire) {
            self.stop()
        } else {
            Permissions
        }
    }
}

struct Channel {
    review: Arc<Review>,
    stop: CancellationToken,
    root: Arc<Root>,
    state: Arc<State>,
    #[cfg(test)]
    notify: Option<tokio::sync::oneshot::Sender<()>>,
}
impl Channel {
    fn check(&self) -> Result<()> {
        current(&self.review, &self.stop, &self.root)
    }
    fn guard(&self) -> io::Result<()> {
        self.check().map_err(|_| {
            self.state.refused.store(true, Ordering::Release);
            io::ErrorKind::PermissionDenied.into()
        })
    }
}
struct Wire {
    channel: Channel,
    socket: TcpStream,
    first: Response,
    in_limit: usize,
    out_limit: usize,
    writes: u16,
}
fn exhausted() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
impl AsyncRead for Wire {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let wire = self.get_mut();
        if buf.remaining() == 0 {
            return Poll::Ready(Ok(()));
        }
        if wire.channel.stop.is_cancelled() {
            return Poll::Ready(Err(io::ErrorKind::Interrupted.into()));
        }
        if wire.first.pending() {
            return wire.first.read(&mut wire.socket, cx, buf);
        }
        // In the ignored hosted test only, park on the first response to the
        // actual first catalog query. The outer select owns the wake-up.
        #[cfg(test)]
        if wire.channel.state.query.load(Ordering::Acquire)
            && let Some(notify) = wire.channel.notify.take()
        {
            let _ = notify.send(());
            return Poll::Pending;
        }
        let n = buf.remaining().min(wire.in_limit);
        if n == 0 {
            return Poll::Ready(Err(exhausted()));
        }
        let mut part = ReadBuf::new(buf.initialize_unfilled_to(n));
        ready!(Pin::new(&mut wire.socket).poll_read(cx, &mut part))?;
        let n = part.filled().len();
        wire.in_limit -= n;
        buf.advance(n);
        Poll::Ready(Ok(()))
    }
}
impl AsyncWrite for Wire {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let wire = self.get_mut();
        if bytes.len() > wire.out_limit || wire.writes == 0 {
            return Poll::Ready(Err(exhausted()));
        }
        wire.channel.guard()?;
        let n = ready!(Pin::new(&mut wire.socket).poll_write(cx, bytes))?;
        if n > 0 {
            wire.channel.state.sent.store(true, Ordering::Release);
            wire.out_limit -= n;
            wire.writes -= 1;
        }
        Poll::Ready(Ok(n))
    }
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let wire = self.get_mut();
        wire.channel.guard()?;
        Pin::new(&mut wire.socket).poll_flush(cx)
    }
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().socket).poll_shutdown(cx)
    }
}
fn valid_columns(index: usize, cols: &[tiberius::Column], expected: &[&str]) -> bool {
    index == 0
        && cols.len() == expected.len()
        && cols.iter().zip(expected).all(|(actual, label)| {
            actual.name() == *label && actual.column_type() == ColumnType::NVarchar
        })
}
fn cell(text: Option<&str>) -> Result<String> {
    text.filter(|value| {
        (1..=128).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_graphic())
    })
    .map(str::to_owned)
    .ok_or(Unconfirmed)
}
async fn read_all(
    client: &mut Client<Compat<Wire>>,
    statement: &Statement,
) -> Result<Vec<Vec<String>>> {
    let mut stream = client
        .simple_query(statement.sql.as_str())
        .await
        .map_err(|_| Unconfirmed)?;
    let mut metadata = false;
    let mut rows = Vec::new();
    while let Some(item) = stream.try_next().await.map_err(|_| Unconfirmed)? {
        match item {
            QueryItem::Metadata(m)
                if !metadata && valid_columns(m.result_index(), m.columns(), statement.names) =>
            {
                metadata = true;
            }
            QueryItem::Row(row)
                if metadata
                    && rows.len() < statement.limit
                    && valid_columns(row.result_index(), row.columns(), statement.names) =>
            {
                let fields = (0..statement.names.len())
                    .map(|i| cell(row.try_get::<&str, _>(i).map_err(|_| Unconfirmed)?))
                    .collect::<Result<Vec<_>>>()?;
                rows.push(fields)
            }
            _ => return Err(Unconfirmed),
        }
    }
    if !metadata {
        return Err(Unconfirmed);
    }
    Ok(rows)
}

fn config(t: &Target, root: &Root, password: &str) -> Result<Config> {
    approved(t)?;
    if !(16..=128).contains(&password.len()) || !password.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(Permissions);
    }
    let mut cfg = Config::new();
    cfg.host(t.host.as_str());
    cfg.port(t.port);
    cfg.database(t.database.as_str());
    cfg.application_name("TaomniCatalog");
    cfg.encryption(EncryptionLevel::Required);
    cfg.trust_cert_ca(root.path());
    cfg.authentication(AuthMethod::sql_server(t.principal.as_str(), password));
    Ok(cfg)
}

async fn run(channel: Channel) -> Result<Projection> {
    channel.check()?;
    let review = channel.review.clone();
    let stop = channel.stop.clone();
    let root = channel.root.clone();
    let state = channel.state.clone();
    let remote = review.remote()?;
    let t = &remote.source.target;
    let socket = remote.route.connect(t).await.map_err(|_| Route)?;
    channel.check()?;
    let cfg = {
        let _lock = review.gate.lock().map_err(|_| Revoked)?;
        let password = remote.source.credential().map_err(|_| Revoked)?;
        config(t, &root, password.as_str())?
    };
    channel.check()?;
    let socket = Wire {
        socket,
        channel,
        first: Response::new(),
        in_limit: MAX_IN,
        out_limit: MAX_OUT,
        writes: MAX_WRITES,
    };
    let mut client = Client::connect(cfg, socket.compat_write())
        .await
        .map_err(|_| state.login_error())?;
    let mut session = None;
    let mut columns = None;
    for step in [
        Check::Authority,
        Check::Columns,
        Check::Columns,
        Check::Authority,
    ] {
        current(&review, &stop, &root).map_err(|_| Unconfirmed)?;
        let statement = Statement::build(t, step, Uuid::new_v4())?;
        #[cfg(test)]
        state.query.store(true, Ordering::Release);
        let rows = read_all(&mut client, &statement).await?;
        current(&review, &stop, &root).map_err(|_| Unconfirmed)?;
        let result = statement.verify(t, rows, &mut session)?;
        if step == Check::Columns {
            if columns.as_ref().is_some_and(|last| last != &result) {
                return Err(Permissions);
            }
            columns = Some(result)
        }
    }
    client.close().await.map_err(|_| Unconfirmed)?;
    current(&review, &stop, &root).map_err(|_| Unconfirmed)?;
    Observation::verify(
        &review.token,
        t,
        columns.ok_or(Permissions)?,
        Evidence::Original(root),
    )
    .map(Projection::SqlserverColumns)
}

async fn restricted(
    review: Arc<Review>,
    stop: CancellationToken,
    #[cfg(test)] notify: Option<tokio::sync::oneshot::Sender<()>>,
) -> Result<Projection> {
    if stop.is_cancelled() || review.access.scope != Scope::SqlserverColumns {
        return Err(Revoked);
    }
    review.check().map_err(|_| Revoked)?;
    let pin = approved(&review.remote()?.source.target)?;
    let root = Root::load(&pin.root_sha256)?;
    let state = Arc::new(State::default());
    let channel = Channel {
        review,
        stop: stop.clone(),
        root,
        state: state.clone(),
        #[cfg(test)]
        notify,
    };
    // Keep connection diagnostics and server-supplied messages out of application tracing.
    let task = run(channel).with_subscriber(tracing::subscriber::NoSubscriber::default());
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(state.stop()),
        value=timeout(Duration::from_secs(12),task)=>value.unwrap_or_else(|_|Err(if state.sent.load(Ordering::Acquire){Unconfirmed}else{Route})),
    }
}

pub(in crate::orchestration::worker_sessions) async fn read(
    review: Arc<Review>,
    stop: CancellationToken,
) -> Result<Projection> {
    restricted(
        review,
        stop,
        #[cfg(test)]
        None,
    )
    .await
}

#[cfg(test)]
pub(in crate::orchestration::worker_sessions) async fn cancel_probe(
    review: &Arc<Review>,
    stop: &CancellationToken,
    notify: tokio::sync::oneshot::Sender<()>,
) -> Result<()> {
    restricted(review.clone(), stop.clone(), Some(notify))
        .await
        .map(|_| ())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r1126_sqlserver_transport_cells_require_a_visible_nonempty_short_scalar() {
        assert!(cell(None).is_err());
        for invalid in ["", " ", "2\n", "1\0", "full text", "Ｘ", &"a".repeat(129)] {
            assert!(cell(Some(invalid)).is_err())
        }
        assert_eq!(cell(Some("16.0.4245.2")).unwrap(), "16.0.4245.2");
    }
    #[test]
    fn r1126_sqlserver_socket_cannot_claim_remote_stop_after_a_partial_write() {
        let state = State::default();
        assert_eq!(state.login_error(), Permissions);
        assert_eq!(state.stop(), Revoked);
        state.sent.store(true, Ordering::Release);
        assert_eq!(state.stop(), Unconfirmed);
        state.refused.store(true, Ordering::Release);
        assert_eq!(state.login_error(), Unconfirmed);
    }

    #[test]
    fn r1126_sqlserver_requires_single_exact_tds_metadata_and_nvarchar_carriers() {
        use tiberius::Column;
        let cols = vec![
            Column::new("session_id".into(), ColumnType::NVarchar),
            Column::new("witness".into(), ColumnType::NVarchar),
        ];
        let expected = &["session_id", "witness"];
        assert!(valid_columns(0, &cols, expected));
        assert!(!valid_columns(1, &cols, expected));
        assert!(!valid_columns(0, &cols[..1], expected));
        assert!(!valid_columns(0, &cols, &["witness", "session_id"]));
        let bad = vec![
            Column::new("session_id".into(), ColumnType::Null),
            cols[1].clone(),
        ];
        assert!(!valid_columns(0, &bad, expected))
    }
}
