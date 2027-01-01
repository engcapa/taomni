"""Qualify the job's private accessibility service before GTK starts, never a case verdict."""
from __future__ import annotations

import os
from pathlib import Path
import re
import stat
import subprocess
import time

BUS = 'org.freedesktop.DBus'
A11Y = 'org.a11y.Bus'
STATUS = 'org.a11y.Status'
REGISTRY = 'org.a11y.atspi.Registry'
FLAG = 'TAOMNI_QA_PRIVATE_JAMMY_A11Y'
LOCAL_BUS = re.compile(r'unix:(?:path|abstract)=/[^;,\s\x00\x27\x22]+(?:,guid=[0-9a-f]{32})?')


def private_wrapper(env):
    if not (env.get(FLAG) == '1' and env.get('GITHUB_ACTIONS') == 'true'
            and env.get('RUNNER_ENVIRONMENT') == 'github-hosted' and not env.get('AT_SPI_BUS_ADDRESS')
            and env.get('NO_AT_BRIDGE', '') in ('', '0') and env.get('GTK_A11Y', '') in ('', 'atspi')
            and re.fullmatch(r'[1-9][0-9]{0,19}', env.get('GITHUB_RUN_ID', ''))
            and re.fullmatch(r':[1-9][0-9]{0,4}(?:\.0)?', env.get('DISPLAY', ''))
            and re.fullmatch(r'unix:(?:path|abstract)=/tmp/dbus-[A-Za-z0-9_-]+(?:,guid=[0-9a-f]{32})?',
                             env.get('DBUS_SESSION_BUS_ADDRESS', ''))):
        return False
    # xvfb-run owns this session's unique X cookie. Check metadata only; never read a cookie.
    cookie = Path(env.get('XAUTHORITY', ''))
    try:
        directory, item = cookie.parent.lstat(), cookie.lstat()
        return (cookie.parent.parent == Path('/tmp') and cookie.parent.name.startswith('xvfb-run.')
                and cookie.name == 'Xauthority' and stat.S_ISDIR(directory.st_mode)
                and stat.S_ISREG(item.st_mode) and item.st_uid == directory.st_uid == os.getuid()
                and not (directory.st_mode | item.st_mode) & 0o077)
    except OSError:
        return False


def launcher_path():
    for p in (Path('/usr/libexec/at-spi-bus-launcher'), Path('/usr/lib/at-spi2-core/at-spi-bus-launcher')):
        try:
            s = p.lstat()
            if stat.S_ISREG(s.st_mode) and s.st_uid == 0 and not s.st_mode & 0o022 and os.access(p, os.X_OK):
                return str(p)
        except OSError:
            pass
    return None


def call(scope, dest, obj, method, *args):
    proc = subprocess.run(['gdbus', 'call', *scope, '--timeout', '2', '--dest', dest,
                           '--object-path', obj, '--method', method, *args],
                          capture_output=True, timeout=3, env={**os.environ, 'LC_ALL': 'C'}, check=False)
    if proc.returncode or not 1 <= len(proc.stdout) <= 1024:
        raise ValueError('service reply unavailable')
    return proc.stdout.decode('ascii').strip()


def qualify(start, *, ask=call, locate=launcher_path, clock=time.monotonic, pause=time.sleep):
    """The caller has independently verified the owned wrapper/display; no setting is written."""
    facts = {'stage': 'private-bus-unavailable', 'registryVerified': False}
    session = ['--session']
    def has_owner(): return ask(session, BUS, '/org/freedesktop/DBus', BUS+'.NameHasOwner', A11Y)
    def pid(): return ask(session, BUS, '/org/freedesktop/DBus', BUS+'.GetConnectionUnixProcessID', A11Y)
    def enabled(): return ask(session, A11Y, '/org/a11y/bus', BUS+'.Properties.Get', STATUS, 'IsEnabled')
    try:
        prior = has_owner()
        if prior == '(true,)':
            # Never take over or change another running service. A read alone is not readiness.
            state = enabled()
            facts['stage'] = {'(<true>,)': 'existing-enabled', '(<false>,)': 'existing-disabled'}.get(state, 'existing-unverified')
            return facts
        if prior != '(false,)':
            return facts
        path = locate()
        if not path:
            facts['stage'] = 'distribution-launcher-unavailable'
            return facts
        # This official launcher process alone gets the memory backend. CLI initial state does
        # not set anybody's GSettings, replace an owner or enable a screen reader/key listener.
        facts['stage'] = 'launcher-did-not-start'
        process = start([path, '--launch-immediately', '--a11y=1'], env={**os.environ, 'GSETTINGS_BACKEND': 'memory'})
        end = clock()+3
        for _ in range(16):
            if process.poll() is not None or clock() > end:
                break
            if has_owner() == '(true,)':
                break
            pause(.15)
        facts['stage'] = 'launcher-ownership-unverified'
        if process.poll() is not None or pid() != f'(uint32 {process.pid},)':
            return facts
        facts['stage'] = 'provider-not-enabled'
        if enabled() != '(<true>,)':
            return facts
        facts['stage'] = 'registry-not-verified'
        address = ask(session, A11Y, '/org/a11y/bus', A11Y+'.GetAddress')
        address = re.fullmatch(r"\('([^']{1,512})',\)", address)
        if not address or not LOCAL_BUS.fullmatch(address[1]):
            return facts
        if ask(['--address', address[1]], REGISTRY, '/org/a11y/atspi/registry', BUS+'.Peer.Ping') != '()':
            return facts
        if process.poll() is None and pid() == f'(uint32 {process.pid},)':
            facts.update(stage='owned-registry-ready-before-app', registryVerified=True)
    except (OSError, ValueError, subprocess.SubprocessError):
        # Record the deficiency, not a pass, fixture skip or reason to omit the original cases.
        pass
    return facts
