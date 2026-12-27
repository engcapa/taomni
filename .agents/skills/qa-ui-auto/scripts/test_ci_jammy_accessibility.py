import os
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import ci_desktop
import ci_jammy_accessibility as probe


class Transport:
    """Only the distro service and D-Bus process boundary are controlled."""
    def __init__(self, *, existing=False):
        self.existing = existing
        self.started = []
        self.calls = []
        self.process = SimpleNamespace(pid=497, poll=lambda: None)
        self.property = '(<true>,)'
        self.owner = '(uint32 497,)'
        self.address = "('unix:path=/tmp/dbus-testfixture',)"
        self.ping = '()'
        self.final_owner = None

    def start(self, cmd, **values):
        self.started.append((cmd, values))
        return self.process

    def ask(self, scope, dest, obj, method, *args):
        self.calls.append((scope, dest, obj, method, args))
        if method == probe.BUS+'.NameHasOwner':
            return '(true,)' if self.existing or self.started else '(false,)'
        if method == probe.BUS+'.GetConnectionUnixProcessID':
            return self.final_owner if self.final_owner and any(c[3].endswith('.Peer.Ping') for c in self.calls) else self.owner
        if method == probe.BUS+'.Properties.Get':
            assert args == (probe.STATUS, 'IsEnabled')
            return self.property
        if method == probe.A11Y+'.GetAddress':
            return self.address
        if method == probe.BUS+'.Peer.Ping':
            assert scope == ['--address', 'unix:path=/tmp/dbus-testfixture']
            assert dest == probe.REGISTRY and obj == '/org/a11y/atspi/registry'
            return self.ping
        raise AssertionError(method)

    def run(self, start=None):
        return probe.qualify(start or self.start, ask=self.ask, locate=lambda:'/usr/libexec/at-spi-bus-launcher',
                             clock=lambda:0., pause=lambda _:None)


class StopAtWindowManager(Exception):
    pass


class JammyAccessibilityTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix='xvfb-run.', dir='/tmp')
        self.addCleanup(self.tmp.cleanup)
        self.cookie = Path(self.tmp.name)/'Xauthority'
        self.cookie.touch(mode=0o600)
        self.env = {probe.FLAG:'1', 'DISPLAY':':99', 'XAUTHORITY':str(self.cookie), 'GITHUB_ACTIONS':'true',
                    'RUNNER_ENVIRONMENT':'github-hosted', 'GITHUB_RUN_ID':'517000',
                    'DBUS_SESSION_BUS_ADDRESS':'unix:abstract=/tmp/dbus-PoSt1'}

    def test_requires_owned_xvfb_and_its_private_job_session(self):
        self.assertTrue(probe.private_wrapper(self.env))
        for changes in ({probe.FLAG:'0'}, {'RUNNER_ENVIRONMENT':'self-hosted'}, {'DISPLAY':'example:99'},
                        {'DBUS_SESSION_BUS_ADDRESS':'unix:path=/run/user/1000/bus'}, {'AT_SPI_BUS_ADDRESS':'unix:path=/tmp/other'},
                        {'GITHUB_ACTIONS':'false'}, {'NO_AT_BRIDGE':'1'}, {'GITHUB_RUN_ID':'scheduled'},
                        {'XAUTHORITY':'/tmp/Xauthority'}, {'DBUS_SESSION_BUS_ADDRESS':'tcp:host=example'},
                        {'DBUS_SESSION_BUS_ADDRESS':'unix:path=/tmp/dbus-first;tcp:host=example'}):
            with self.subTest(changes=changes):
                self.assertFalse(probe.private_wrapper({**self.env, **changes}))
        self.cookie.chmod(0o644)
        self.assertFalse(probe.private_wrapper(self.env))
        self.cookie.unlink()
        self.cookie.symlink_to(Path(self.tmp.name)/'nonexistent')
        self.assertFalse(probe.private_wrapper(self.env))

    def test_never_reconfigures_an_existing_provider(self):
        for setting, stage in [('(<true>,)','existing-enabled'),('(<false>,)','existing-disabled'),('garbage','existing-unverified')]:
            io = Transport(existing=True);io.property = setting
            self.assertEqual(io.run(), {'stage':stage, 'registryVerified':False})
            self.assertFalse(io.started)
            self.assertEqual([c[3] for c in io.calls], [probe.BUS+'.NameHasOwner', probe.BUS+'.Properties.Get'])

    def test_qualifies_only_the_same_live_owner_and_real_registry_reply(self):
        io = Transport()
        with patch.dict(os.environ, {'GSETTINGS_BACKEND':'not-the-job-backend'}):
            self.assertEqual(io.run(), {'stage':'owned-registry-ready-before-app', 'registryVerified':True})
            self.assertEqual(os.environ['GSETTINGS_BACKEND'], 'not-the-job-backend')
        self.assertEqual(io.started[0][0], ['/usr/libexec/at-spi-bus-launcher','--launch-immediately','--a11y=1'])
        self.assertEqual(io.started[0][1]['env']['GSETTINGS_BACKEND'], 'memory')
        self.assertTrue(all('Properties.Set' not in c[3] for c in io.calls))

    def test_race_unsupported_provider_and_remote_or_malformed_addresses_never_qualify(self):
        for attr, value, stage in [('owner','(uint32 499,)','launcher-ownership-unverified'),
                                  ('property','(<false>,)','provider-not-enabled'),
                                  ('address',"('tcp:host=elsewhere',)",'registry-not-verified'),
                                  ('address',"('unix:path=/tmp/dbus-xx;tcp:host=elsewhere',)",'registry-not-verified'),
                                  ('ping','(false,)','registry-not-verified'),
                                  ('final_owner','(uint32 499,)','registry-not-verified')]:
            io = Transport();setattr(io, attr, value)
            with self.subTest(attr=attr, value=value):
                self.assertEqual(io.run(), {'stage':stage, 'registryVerified':False})
                if attr in ('owner','address','property'):
                    self.assertFalse(any(c[3].endswith('.Peer.Ping')for c in io.calls))

    def test_unavailable_read_does_not_become_qualification_or_abort_other_cases(self):
        for exc in (OSError('service missing'), ValueError('malformed'), subprocess.TimeoutExpired('test', .01)):
            def unavailable(*_): raise exc
            self.assertEqual(probe.qualify(lambda *_:self.fail(), ask=unavailable),
                             {'stage':'private-bus-unavailable','registryVerified':False})
        io=Transport()
        self.assertEqual(probe.qualify(io.start, ask=io.ask, locate=lambda:None)['stage'],
                         'distribution-launcher-unavailable')
        self.assertFalse(io.started)

    def test_original_jammy_entry_qualifies_registry_before_first_window_manager(self):
        io=Transport(); facts={};desk=ci_desktop.Desktop(Path(self.tmp.name), [], 'ubuntu-22.04-x11')
        real_qualify=probe.qualify
        def start(cmd, **kw):
            if cmd[0]=='lxqt-session':
                raise StopAtWindowManager
            return io.start(cmd, **kw)
        def checked(start):
            return real_qualify(start, ask=io.ask, locate=lambda:'/usr/libexec/at-spi-bus-launcher')
        with patch.dict(os.environ, self.env, clear=True), patch.object(desk,'start',side_effect=start), \
             patch.object(ci_desktop.platform,'freedesktop_os_release',return_value={'ID':'ubuntu','VERSION_ID':'22.04'}), \
             patch.object(ci_desktop.subprocess,'check_output',return_value='XTEST'), patch.object(probe,'qualify',side_effect=checked):
            try:
                with self.assertRaises(StopAtWindowManager): desk._linux(facts)
            finally:
                if desk.temporary: desk.temporary.cleanup()
        self.assertEqual(facts.get('x11_accessibility'), {'stage':'owned-registry-ready-before-app','registryVerified':True})
        self.assertEqual(len(io.started), 1)


if __name__ == '__main__':
    unittest.main()
