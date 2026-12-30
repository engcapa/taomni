//! A missing key must not be reported as an all-false membership result.
//! WATCH protects the verified type until EXEC. One bounded SMISMEMBER
//! observes every approved member at once without asking for other names.
use super::super::{
    Failure::*,
    Result, Scalar,
    wire::{exact, exchange, receive, send},
};
use tokio::io::{AsyncRead, AsyncWrite};
use zeroize::Zeroizing;

pub(super) async fn read<T: AsyncRead + AsyncWrite + Unpin>(
    channel: &mut T,
    key: &str,
    members: &[String],
    live: impl Fn() -> Result<()>,
) -> Result<Zeroizing<Vec<u8>>> {
    if !super::selection(key, members) {
        return Err(Failed);
    }
    live()?;
    if !matches!(exchange(channel, &["WATCH", key], 0).await?, Scalar::Ok) {
        return Err(Failed);
    }
    live()?;
    send(channel, &["TYPE", key]).await?;
    exact(channel, b"+set\r\n").await?;
    live()?;
    if !matches!(exchange(channel, &["MULTI"], 0).await?, Scalar::Ok) {
        return Err(Failed);
    }
    let mut check = vec!["SMISMEMBER", key];
    check.extend(members.iter().map(String::as_str));
    live()?;
    send(channel, &check).await?;
    exact(channel, b"+QUEUED\r\n").await?;
    live()?;
    send(channel, &["EXEC"]).await?;
    // Exactly one nested RESP2 result with the approved length. Null
    // transactions, error frames, bulk text and noncanonical bits fail.
    exact(channel, format!("*1\r\n*{}\r\n", members.len()).as_bytes()).await?;
    let mut values = Zeroizing::new(Vec::with_capacity(members.len()));
    for _ in members {
        live()?;
        let Scalar::Exists(found) = receive(channel, 0).await? else {
            return Err(Failed);
        };
        values.push(u8::from(found));
    }
    live()?;
    Ok(values)
}
