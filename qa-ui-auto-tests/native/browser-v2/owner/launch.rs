//! One desktop, one private control and at most one live isolated engine.
//! No plugin or renderer supplies a path, option, URI, environment or command.
use super::isolated::{Entry, command, expect};
use super::{containment::ProcessContainment, ensure, pinned};
use std::io::{self, Write};
use std::os::unix::net::UnixDatagram;
use std::process::Child;
use std::time::{Duration, Instant};

impl Entry {
    fn parse(value: &[u8]) -> io::Result<Self> {
        match value {
            b"open/host" => Ok(Self::Host),
            b"open/direct" => Ok(Self::Direct),
            b"open/display-blank" => Ok(Self::Display),
            b"open/host-display-blank" => Ok(Self::HostedDisplay),
            _ => Err(io::Error::other("unknown launch mode")),
        }
    }
}

fn send(peer: &UnixDatagram, message: &[u8]) -> io::Result<()> {
    ensure(peer.send(message)? == message.len())
}

fn packet(peer: &UnixDatagram) -> io::Result<Vec<u8>> {
    let mut value = [0; 64];
    let size = peer.recv(&mut value)?;
    ensure(size > 0 && size < value.len())?;
    Ok(value[..size].to_owned())
}

fn session(child: &mut Child, peer: &UnixDatagram, can_lose: bool) -> io::Result<bool> {
    super::kernel::bind(peer, child.id())?;
    let output = child.stdout.as_mut().expect("piped output");
    let deadline = Instant::now() + Duration::from_secs(38);
    expect(output, b"blank\n", deadline)?;
    send(peer, b"blank")?;
    peer.set_read_timeout(Some(Duration::from_secs(8)))?;
    let (request, response, lost): (&[u8], &[u8], bool) = match packet(peer)?.as_slice() {
        b"close" => (b"close\n", b"closed\n", false),
        b"entry-loss" if can_lose => (b"entry-loss\n", b"lost\n", true),
        _ => return Err(io::Error::other("invalid owner action")),
    };
    child
        .stdin
        .take()
        .expect("piped input")
        .write_all(request)?;
    expect(output, response, deadline)?;
    loop {
        if let Some(status) = child.try_wait()? {
            ensure(status.success())?;
            break;
        }
        ensure(Instant::now() < deadline)?;
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(lost)
}

fn launch(entry: Entry, peer: &UnixDatagram, reopened: bool) -> io::Result<bool> {
    pinned::check()?;
    let mut cmd = command(entry, reopened)?;
    let mut owner = ProcessContainment::prepare(&mut cmd)?;
    let mut child = cmd.spawn()?;
    owner.attach(&child)?;
    let can_lose = !reopened && matches!(entry, Entry::Display | Entry::HostedDisplay);
    let result = session(&mut child, peer, can_lose);
    owner.terminate_confirmed(&mut child, Instant::now() + Duration::from_secs(5))?;
    result
}

pub fn run(peer: &UnixDatagram) -> io::Result<()> {
    send(peer, b"desktop")?;
    let entry = Entry::parse(&packet(peer)?)?;
    if launch(entry, peer, false)? {
        // No automatic retry. Only this exact desktop may reopen the same
        // signed entry once, after confirmation of the previous teardown.
        send(peer, b"loss-reaped")?;
        ensure(packet(peer)? == b"reopen")?;
        ensure(!launch(entry, peer, true)?)?;
    }
    send(peer, b"reaped")
}
