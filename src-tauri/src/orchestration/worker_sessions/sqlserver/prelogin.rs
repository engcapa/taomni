//! TDS 7.x PRELOGIN. Buffer exactly one short, complete server response
//! before passing it to the driver. Reject an absent/disabled TLS option,
//! duplicate or aliased options, MARS or an unsupported extension.
//! This pre-authentication frame is not a substitute for TLS or SERVERPROPERTY.
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};
use tokio::io::{AsyncRead, ReadBuf};

const HEADER: usize = 8;
const MAX: usize = 512;
pub(super) struct Response {
    bytes: [u8; MAX],
    filled: usize,
    end: usize,
    delivered: usize,
}
impl Response {
    pub fn new() -> Self {
        Self {
            bytes: [0; MAX],
            filled: 0,
            end: HEADER,
            delivered: 0,
        }
    }
    pub fn pending(&self) -> bool {
        self.delivered < self.end
    }
    pub fn read<S: AsyncRead + Unpin>(
        &mut self,
        socket: &mut S,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while self.filled < self.end {
            let mut buf = ReadBuf::new(&mut self.bytes[self.filled..self.end]);
            ready!(Pin::new(&mut *socket).poll_read(cx, &mut buf))?;
            if buf.filled().is_empty() {
                return Poll::Ready(Err(invalid()));
            }
            self.filled += buf.filled().len();
            if self.filled == HEADER {
                self.end = length(&self.bytes[..HEADER])?;
            } else if self.filled == self.end {
                validate(&self.bytes[HEADER..self.end])?;
            }
        }
        let n = out.remaining().min(self.end - self.delivered);
        out.put_slice(&self.bytes[self.delivered..self.delivered + n]);
        self.delivered += n;
        Poll::Ready(Ok(()))
    }
}
fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
}
fn length(header: &[u8]) -> io::Result<usize> {
    let [0x04, 0x01, a, b, _, _, _, 0] = header else {
        return Err(invalid());
    };
    let n = u16::from_be_bytes([*a, *b]) as usize;
    (HEADER + 18..=MAX)
        .contains(&n)
        .then_some(n)
        .ok_or_else(invalid)
}
fn validate(data: &[u8]) -> io::Result<()> {
    let mut i = 0;
    let mut seen = [false; 7];
    let mut spans = Vec::new();
    loop {
        let tag = *data.get(i).ok_or_else(invalid)?;
        if tag == 255 {
            i += 1;
            break;
        }
        if i == 0 && tag != 0 {
            return Err(invalid());
        }
        let present = seen.get_mut(tag as usize).ok_or_else(invalid)?;
        if std::mem::replace(present, true) {
            return Err(invalid());
        }
        let [_, a, b, c, d] = data.get(i..i + 5).ok_or_else(invalid)? else {
            return Err(invalid());
        };
        let start = u16::from_be_bytes([*a, *b]) as usize;
        let end = start + u16::from_be_bytes([*c, *d]) as usize;
        let value = data.get(start..end).ok_or_else(invalid)?;
        match (tag, value) {
            (0, [16, 0, _, _, _, _])
            | (1, [1])
            | (2, [0])
            | (3, [] | [0, 0, 0, 0])
            | (4, [0])
            | (6, [0]) => {}
            _ => return Err(invalid()),
        }
        if !value.is_empty() {
            spans.push((start, end))
        }
        i += 5;
    }
    if !seen[0] || !seen[1] {
        return Err(invalid());
    }
    spans.sort_unstable();
    for (start, end) in spans {
        if i != start {
            return Err(invalid());
        }
        i = end;
    }
    if i != data.len() {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response() -> Vec<u8> {
        vec![
            0, 0, 21, 0, 6, 1, 0, 27, 0, 1, 3, 0, 28, 0, 0, 4, 0, 28, 0, 1, 255, 16, 0, 16, 146, 0,
            2, 1, 0,
        ]
    }
    #[test]
    fn r1126_sqlserver_prelogin_rejects_downgrade_or_nonlocal_extensions_before_login() {
        let good = response();
        validate(&good).unwrap();
        for (pos, n) in [
            (0, 1),
            (5, 6),
            (10, 1),
            (15, 7),
            (21, 15),
            (22, 1),
            (27, 0),
            (27, 2),
            (27, 3),
            (27, 0x81),
            (28, 1),
        ] {
            let mut data = good.clone();
            data[pos] = n;
            assert!(validate(&data).is_err(), "{pos} => {n}");
        }
    }
    #[test]
    fn r1126_sqlserver_prelogin_requires_complete_nonoverlapping_frame_and_token_table() {
        let good = response();
        for end in 0..good.len() {
            assert!(validate(&good[..end]).is_err())
        }
        for (pos, n) in [
            (2, 0),
            (2, 22),
            (4, 5),
            (7, 21),
            (7, 250),
            (9, 0),
            (14, 1),
            (20, 0),
        ] {
            let mut data = good.clone();
            data[pos] = n;
            assert!(validate(&data).is_err())
        }
        let mut extra = good;
        extra.push(0);
        assert!(validate(&extra).is_err());
        let h = [4, 1, 0, 37, 0, 0, 1, 0];
        assert_eq!(length(&h).unwrap(), 37);
        for (pos, n) in [(0, 18), (1, 0), (1, 2), (2, 2), (3, 25), (7, 1)] {
            let mut value = h;
            value[pos] = n;
            assert!(length(&value).is_err())
        }
    }
}
