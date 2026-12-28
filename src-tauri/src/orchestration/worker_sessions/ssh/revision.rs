//! Fixed read-only Git operation. Accept one canonical object name and an
//! independent SSH exit status. No log line can stand in for the latter.
use super::*;
use zeroize::Zeroizing;

pub(super) fn command(pin: &Pin) -> Result<String> {
    if !pin.valid(super::super::Engine::Ssh) {
        return Err(Revoked);
    }
    let root = &pin.root;
    Ok(format!(
        "cd '{root}' && test \"$(pwd -P)\" = '{root}' && test -d .git && test ! -L .git && \
        exec /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C GIT_DIR=./.git GIT_CONFIG_NOSYSTEM=1 \
        GIT_NO_LAZY_FETCH=1 GIT_OPTIONAL_LOCKS=0 GIT_NO_REPLACE_OBJECTS=1 GIT_ALLOW_PROTOCOL= \
        GIT_TERMINAL_PROMPT=0 /usr/bin/git -c core.hooksPath=/dev/null -c core.fsmonitor=false \
        rev-parse --verify --end-of-options 'HEAD^{{commit}}'"
    ))
}

#[derive(Default)]
pub(super) struct Reply {
    data: Zeroizing<Vec<u8>>,
    eof: bool,
    status: Option<u32>,
}

impl Reply {
    pub(super) fn push(&mut self, msg: ChannelMsg) -> Result<bool> {
        match msg {
            ChannelMsg::Data { data }
                if !self.eof && self.data.len().saturating_add(data.len()) <= 65 =>
            {
                self.data.extend_from_slice(&data)
            }
            ChannelMsg::ExitStatus { exit_status } if self.status.is_none() => {
                self.status = Some(exit_status)
            }
            ChannelMsg::Eof if !self.eof => self.eof = true,
            ChannelMsg::Close if self.eof && self.status.is_some() => return Ok(true),
            ChannelMsg::WindowAdjusted { .. } => {}
            _ => return Err(Unconfirmed),
        }
        Ok(false)
    }

    pub(super) fn result(self, expected: &str) -> Result<Projection> {
        if !self.eof || self.status != Some(0) {
            return Err(Failed);
        }
        let id = std::str::from_utf8(&self.data)
            .map_err(|_| Failed)?
            .strip_suffix('\n')
            .ok_or(Failed)?;
        if !pin::hex_digest(id) || id.len() != expected.len() {
            return Err(Failed);
        }
        Ok(Projection::RevisionMatch(id == expected))
    }
}

pub(super) async fn compare(mut channel: SessionChannel, pin: &Pin) -> Result<Projection> {
    let request = command(pin)?;
    let expected = pin.expected_revision.as_deref().ok_or(Revoked)?;
    channel
        .exec(true, request.into_bytes())
        .await
        .map_err(|_| Unconfirmed)?;
    accepted(&mut channel).await?;
    channel.eof().await.map_err(|_| Unconfirmed)?;
    let mut reply = Reply::default();
    while let Some(msg) = channel.wait().await {
        if reply.push(msg)? {
            return reply.result(expected);
        }
    }
    Err(Unconfirmed)
}
