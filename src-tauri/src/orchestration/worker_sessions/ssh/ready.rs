//! A one-request SSH forward. The caller can never select a network
//! destination, supply HTTP bytes or read the remote server's raw response.
use super::*;
use crate::orchestration::worker_sessions::{
    now_ms,
    tunnel::{ADDRESS, PORT},
};
use std::net::{Ipv4Addr, SocketAddr};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

const REQUEST: &[u8] = b"GET /ready HTTP/1.0\r\nHost: 127.0.0.1:48117\r\nConnection: close\r\n\r\n";
const UP:&[u8]=b"HTTP/1.0 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\nready\n";
const WAIT:&[u8]=b"HTTP/1.0 503 Service Unavailable\r\nContent-Type: text/plain\r\nContent-Length: 8\r\nConnection: close\r\n\r\nwaiting\n";

fn exact_peer(address: SocketAddr, incoming: SocketAddr, outgoing: SocketAddr) -> bool {
    address.is_ipv4()
        && address.ip() == Ipv4Addr::LOCALHOST
        && address.port() != 0
        && incoming.is_ipv4()
        && incoming.ip() == Ipv4Addr::LOCALHOST
        && incoming.port() != 0
        && incoming != address
        && incoming == outgoing
}

fn response(bytes: &[u8]) -> Result<bool> {
    match bytes {
        UP => Ok(true),
        WAIT => Ok(false),
        _ => Err(Unconfirmed),
    }
}

struct Reply(Vec<u8>);

impl Reply {
    fn push(&mut self, data: &[u8]) -> Result<()> {
        if data.is_empty() || data.len() > WAIT.len().saturating_sub(self.0.len()) {
            return Err(Unconfirmed);
        }
        self.0.extend_from_slice(data);
        if !(UP.starts_with(&self.0) || WAIT.starts_with(&self.0)) {
            return Err(Unconfirmed);
        }
        Ok(())
    }
}

async fn receive(channel: &mut SessionChannel) -> Result<bool> {
    let mut eof = false;
    let mut data = Reply(Vec::new());
    loop {
        match channel.wait().await {
            Some(ChannelMsg::WindowAdjusted { .. }) => continue,
            Some(ChannelMsg::Data { data: next }) if !eof => data.push(&next)?,
            Some(ChannelMsg::Eof) if !eof => eof = true,
            None | Some(ChannelMsg::Close) if eof => return response(&data.0),
            _ => return Err(Unconfirmed),
        }
    }
}

// The only admitted peer is the loopback connection initiated by Core for
// this specific human request. Even another local client guessing the port
// can at most cause rejection. It cannot make an outbound request.
async fn pair(listener: TcpListener, addr: SocketAddr) -> Result<(TcpStream, TcpStream)> {
    let client = TcpStream::connect(addr).await.map_err(|_| Route)?;
    let (server, peer) = listener.accept().await.map_err(|_| Route)?;
    drop(listener);
    if !exact_peer(addr, peer, client.local_addr().map_err(|_| Route)?)
        || client.peer_addr().map_err(|_| Route)? != addr
        || server.local_addr().map_err(|_| Route)? != addr
    {
        return Err(Revoked);
    }
    Ok((client, server))
}

async fn bounded(socket: &mut TcpStream, max: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    socket
        .take(max as u64 + 1)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| Unconfirmed)?;
    if bytes.len() > max {
        return Err(Unconfirmed);
    }
    Ok(bytes)
}

pub(super) async fn listen(
    review: &Arc<Review>,
    session: &client::Handle<Host>,
    checked: &AtomicBool,
) -> Result<Projection> {
    let control = review.tunnel().map_err(|_| Revoked)?;
    current(review).await?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .map_err(|_| Route)?;
    let addr = listener.local_addr().map_err(|_| Route)?;
    if addr.ip() != Ipv4Addr::LOCALHOST || addr.port() == 0 {
        return Err(Route);
    }
    current(review).await?;
    control
        .wait_for_read(addr.port())
        .await
        .map_err(|_| Revoked)?;
    current(review).await?;
    let (mut client, mut forward) = pair(listener, addr).await?;
    client.write_all(REQUEST).await.map_err(|_| Route)?;
    client.shutdown().await.map_err(|_| Route)?;
    let request = bounded(&mut forward, REQUEST.len()).await?;
    if request != REQUEST || !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    current(review).await?;
    let port = client.local_addr().map_err(|_| Route)?.port();
    let mut channel = session
        .channel_open_direct_tcpip(ADDRESS, PORT.into(), ADDRESS, port.into())
        .await
        .map_err(|_| Permissions)?;
    current(review).await?;
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    channel.data(&request[..]).await.map_err(|_| Unconfirmed)?;
    channel.eof().await.map_err(|_| Unconfirmed)?;
    let ready = receive(&mut channel).await?;
    current(review).await?;
    if !checked.load(Ordering::Acquire) {
        return Err(Revoked);
    }
    forward
        .write_all(if ready { UP } else { WAIT })
        .await
        .map_err(|_| Unconfirmed)?;
    forward.shutdown().await.map_err(|_| Unconfirmed)?;
    let observed = response(&bounded(&mut client, WAIT.len()).await?)?;
    if ready != observed {
        return Err(Unconfirmed);
    }
    drop(forward);
    drop(client);
    current(review).await?;
    control.complete(review, observed).map_err(|_| Revoked)
}

pub(super) async fn run(review: Arc<Review>, stop: CancellationToken) -> Result<Projection> {
    let grant = review.tunnel().map_err(|_| Revoked)?;
    let actor =
        u64::try_from(review.access.deadline.saturating_sub(now_ms())).map_err(|_| Revoked)?;
    let left = grant
        .left()
        .map_err(|_| Revoked)?
        .min(Duration::from_millis(actor));
    if left.is_zero() {
        return Err(Revoked);
    }
    tokio::select! {
        biased;
        _=stop.cancelled()=>Err(if grant.sent(){Unconfirmed}else{Cancelled}),
        result=tokio::time::timeout(left,exchange(&review))=>result.map_err(|_|if grant.sent(){Unconfirmed}else{Revoked})?,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn r861_only_the_exact_owner_loopback_peer_can_request_a_direct_channel() {
        let local = SocketAddr::from(([127, 0, 0, 1], 23111));
        let caller = SocketAddr::from(([127, 0, 0, 1], 23112));
        assert!(exact_peer(local, caller, caller));
        for candidate in [
            "0.0.0.0:23111",
            "127.0.0.2:23111",
            "127.0.0.1:0",
            "[::1]:23111",
            "[::ffff:127.0.0.1]:23111",
        ] {
            let wrong = candidate.parse().unwrap();
            assert!(!exact_peer(wrong, caller, caller));
            assert!(!exact_peer(local, wrong, wrong));
        }
        assert!(!exact_peer(local, local, local));
        assert!(!exact_peer(local, caller, local));
        assert_eq!(
            REQUEST,
            format!("GET /ready HTTP/1.0\r\nHost: {ADDRESS}:{PORT}\r\nConnection: close\r\n\r\n")
                .as_bytes()
        );
    }

    #[test]
    fn r861_exact_public_health_frames_survive_arbitrary_fragmentation_without_releasing_other_bytes()
     {
        for (frame, expected) in [(UP, true), (WAIT, false)] {
            for count in 1..=frame.len() {
                let mut reply = Reply(Vec::new());
                for chunk in frame.chunks(count) {
                    reply.push(chunk).unwrap();
                }
                assert_eq!(response(&reply.0).unwrap(), expected);
                assert!(reply.push(b"\r").is_err());
            }
            for n in 0..frame.len() {
                assert!(response(&frame[..n]).is_err());
                let mut changed = frame.to_vec();
                changed[n] ^= 1;
                assert!(Reply(Vec::new()).push(&changed).is_err());
            }
        }
        for invalid in [
            &b""[..],
            b"HTTP/1.1 302 Found\r\nLocation: /",
            b"HTTP/1.0 200 OK\r\nSet-Cookie: x",
            b"ready\n",
            b"\0",
        ] {
            assert!(Reply(Vec::new()).push(invalid).is_err());
        }
    }
}
