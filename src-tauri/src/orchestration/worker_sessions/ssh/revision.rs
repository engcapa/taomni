//! Fixed read-only Git operation. Accept one canonical object name and an
//! independent SSH exit status. No log line can stand in for the latter.
use super::*;
use zeroize::Zeroizing;

pub(super) fn command(pin: &Pin) -> Result<String> {
    git_command(pin, Scope::SshRevision)
}

pub(super) fn git_command(pin: &Pin, scope: Scope) -> Result<String> {
    let object = match scope {
        Scope::SshRevision if pin.expected_revision.is_some() => "HEAD^{commit}",
        Scope::SshTree if pin.expected_tree.is_some() => "HEAD^{tree}",
        _ => return Err(Revoked),
    };
    if !pin.valid(super::super::Engine::Ssh) {
        return Err(Revoked);
    }
    let root = &pin.root;
    Ok(format!(
        "cd '{root}' && test \"$(pwd -P)\" = '{root}' && test -d .git && test ! -L .git && \
        exec /usr/bin/env -i PATH=/usr/bin:/bin LC_ALL=C GIT_DIR=./.git GIT_CONFIG_NOSYSTEM=1 \
        GIT_NO_LAZY_FETCH=1 GIT_OPTIONAL_LOCKS=0 GIT_NO_REPLACE_OBJECTS=1 GIT_ALLOW_PROTOCOL= \
        GIT_TERMINAL_PROMPT=0 /usr/bin/git -c core.hooksPath=/dev/null -c core.fsmonitor=false \
        rev-parse --verify --end-of-options '{object}'"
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

    #[cfg(test)]
    pub(super) fn result(self, expected: &str) -> Result<Projection> {
        self.matches(expected).map(Projection::RevisionMatch)
    }

    pub(super) fn matches(self, expected: &str) -> Result<bool> {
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
        Ok(id == expected)
    }
}

pub(super) async fn compare(channel: SessionChannel, pin: &Pin) -> Result<Projection> {
    compare_object(channel, pin, Scope::SshRevision)
        .await
        .map(Projection::RevisionMatch)
}

pub(super) async fn compare_object(
    mut channel: SessionChannel,
    pin: &Pin,
    scope: Scope,
) -> Result<bool> {
    let (request, expected) = match scope {
        Scope::SshRevision => (command(pin)?, pin.expected_revision.as_deref()),
        Scope::SshTree => (git_command(pin, scope)?, pin.expected_tree.as_deref()),
        _ => return Err(Revoked),
    };
    let expected = expected.ok_or(Revoked)?;
    channel
        .exec(true, request.into_bytes())
        .await
        .map_err(|_| Unconfirmed)?;
    accepted(&mut channel).await?;
    channel.eof().await.map_err(|_| Unconfirmed)?;
    let mut reply = Reply::default();
    while let Some(msg) = channel.wait().await {
        if reply.push(msg)? {
            return reply.matches(expected);
        }
    }
    Err(Unconfirmed)
}
