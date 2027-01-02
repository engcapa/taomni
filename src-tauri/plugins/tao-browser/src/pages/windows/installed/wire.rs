use super::{
    Installed, Launch, Runtime, append, failed,
    filter::{Boundary, Guard},
    job, path_str, receive, send,
};
use crate::pages::bootstrap::{self, Route};
use std::{
    fs::File,
    io, thread,
    time::{Duration, Instant},
};

fn relay(install: &Installed, request: &Launch<'_>) -> io::Result<u16> {
    let index = &install.index;
    request
        .relay_port
        .filter(|&port| {
            port >= 1024 && ![index.site, index.proxy, index.tls, index.reject].contains(&port)
        })
        .ok_or_else(failed)
}

pub(super) fn prepare(
    install: &Installed,
    req: &Launch<'_>,
    runtime: &Runtime,
    public: bool,
) -> io::Result<(Boundary, Vec<u8>)> {
    let startup = job::local_name(&runtime.startup)?;
    let startup = path_str(&startup)?;
    if !public {
        // The legacy packet can authorize a single pinned origin and only
        // with a nonzero mandatory relay. There is no public scope sentinel.
        let port = relay(install, req)?;
        if req.context.relay.is_some() {
            return Err(failed());
        }
        let mut packet = Vec::new();
        for item in [
            15807u32,
            req.owner.route_revision.try_into().map_err(|_| failed())?,
            port.into(),
            u32::from(req.initial.port().ok_or_else(failed)?),
        ] {
            packet.extend_from_slice(&item.to_le_bytes());
        }
        append(&mut packet, path_str(req.root_cache)?)?;
        append(
            &mut packet,
            req.identity_cache.map(path_str).transpose()?.unwrap_or(""),
        )?;
        append(&mut packet, startup)?;
        append(&mut packet, req.initial.as_str())?;
        return Ok((Boundary::Restricted(port), packet));
    }

    let (route, boundary) = if install.desktop() || install.peers.is_some() {
        let route = Route::resolve(req.network, req.context.relay.as_deref())?;
        match route {
            Route::AuthenticatedRelay(port) if relay(install, req)? == port => {}
            Route::NativeDirect | Route::NativeProxy(..) if req.relay_port.is_none() => {}
            _ => return Err(failed()),
        }
        let boundary = match (install.desktop(), &install.peers) {
            (true, None) => Boundary::Desktop(bootstrap::desktop::DesktopRoute::new(route)?),
            (false, Some(peers)) => Boundary::Native(Guard::install(runtime, route, peers)?),
            _ => return Err(failed()),
        };
        (route, boundary)
    } else {
        let port = relay(install, req)?;
        (Route::AuthenticatedRelay(port), Boundary::Restricted(port))
    };
    let launch = bootstrap::Launch {
        owner: req.owner,
        context: req.context,
        route,
        destination: Some(req.initial),
    };
    let mut packet = match boundary {
        Boundary::Restricted(_) => launch.restricted()?,
        Boundary::Desktop(_) | Boundary::Native(_) => launch.packet()?,
        Boundary::Diagnostic { .. } => return Err(failed()),
    };
    append(&mut packet, startup)?;
    Ok((boundary, packet))
}

pub(super) fn byte(pipe: &mut File, until: Instant) -> io::Result<u8> {
    while Instant::now() < until {
        if let Some(value) = receive(pipe)? {
            return Ok(value);
        }
        thread::sleep(Duration::from_millis(2));
    }
    Err(io::ErrorKind::TimedOut.into())
}

pub(super) fn exchange(
    control: &mut File,
    packet: &[u8],
    public: bool,
    until: Instant,
) -> io::Result<()> {
    if byte(control, until)? != b'B' {
        return Err(failed());
    }
    send(control, packet)?;
    if public {
        for &expected in packet.get(28..124).ok_or_else(failed)? {
            if byte(control, until)? != expected {
                return Err(failed());
            }
        }
    }
    Ok(())
}
