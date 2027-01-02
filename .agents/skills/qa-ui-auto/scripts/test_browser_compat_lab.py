"""No-network contracts for synthetic origins, private test trust and proxy scope."""
import asyncio
import json
import os
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

from qa_ui_auto.fixtures.browser_compat import lab_access as access
from qa_ui_auto.fixtures.browser_compat import route_socket
from qa_ui_auto.fixtures.browser_compat.lab_proxy import Proxies
from qa_ui_auto.steps import StepError


class LabIsolationTests(unittest.TestCase):
    def test_lab_refuses_the_normal_user_and_the_public_fixture(self):
        for env in ({}, {"GITHUB_ACTIONS": "true"}, {"TAOMNI_QA_BROWSER_LAB": "disposable-runner"}):
            with patch.dict(os.environ, env, clear=True), self.assertRaises(StepError):
                access.scoped_aliases(None, "example.invalid")
        with patch.dict(os.environ, {"TAOMNI_QA_BROWSER_PUBLIC": "1"}), self.assertRaises(StepError):
            access.Access(SimpleNamespace(number=4))

    def test_optional_ice_interface_must_be_a_single_isolated_kernel_dummy(self):
        link = {"linkinfo": {"info_kind": "dummy"},
                "addr_info": [{"family": "inet", "local": "192.0.2.8", "prefixlen": 32}]}
        links = [(1, "lo"), (2, "rtc0")]
        with patch.dict(os.environ, {}, clear=True), patch.object(access.socket, "if_nameindex") as interfaces, \
                patch.object(access, "command") as command:
            interfaces.return_value = links[:1]
            self.assertTrue(access.isolated_interfaces())
            interfaces.return_value = links
            self.assertFalse(access.isolated_interfaces())
            command.assert_not_called()
            os.environ["TAOMNI_QA_BROWSER_LAB_ICE"] = "1"
            for wrong in (links[:1], [*links, (3, "outside")], [(1, "lo"), (2, "eth0")]):
                interfaces.return_value = wrong
                self.assertFalse(access.isolated_interfaces())
            interfaces.return_value = links
            for wrong in (dict(link, linkinfo={"info_kind": "veth"}), dict(link, master="br0"),
                          dict(link, addr_info=2 * link["addr_info"]),
                          dict(link, addr_info=[dict(link["addr_info"][0], prefixlen=24)])):
                command.return_value = json.dumps([wrong])
                self.assertFalse(access.isolated_interfaces())
            for v4, v6 in (("route", ""), ("", "route"), ("", "")):
                command.side_effect = [json.dumps([link]), v4, v6]
                self.assertEqual(access.isolated_interfaces(), not v4 and not v6)

    def test_diagnostics_never_install_a_test_root(self):
        case = SimpleNamespace(number=6, stack=Mock())
        case.stack.enter_context.return_value = "."
        with patch.object(access, "scoped_aliases"), patch.object(access, "install") as install, \
                patch.object(access.tempfile, "TemporaryDirectory"), self.assertRaises(StepError):
            access.Access(case)
        install.assert_not_called()

    def test_never_import_in_an_existing_user_store(self):
        with tempfile.TemporaryDirectory() as raw:
            home = Path(raw).resolve()
            db = home / ".pki/nssdb"
            db.mkdir(parents=True)
            (db / "cert9.db").write_bytes(b"previous")
            with patch.object(access, "command") as command, self.assertRaises(StepError):
                access.nss(home, "fixture.pem", "label")
            command.assert_not_called()
            self.assertEqual((db / "cert9.db").read_bytes(), b"previous")


class LabTunnelTests(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.lab = SimpleNamespace(access=SimpleNamespace(name="owned.example.org", secure=True), errors=[])
        self.control = Proxies(self.lab)

    async def test_proxy_authorization_is_rejected_and_redacted_before_origin_dispatch(self):
        from multidict import CIMultiDict
        from qa_ui_auto.fixtures.browser_compat.lab import Lab

        for name in ("Proxy-Authorization", "proxy-authorization", "pRoXy-auTHoriZation"):
            with self.subTest(name=name):
                self.lab.errors.clear()
                request = SimpleNamespace(headers=CIMultiDict({name: "Basic must-not-be-logged"}))
                response = await Lab.handle(self.lab, request)
                self.assertEqual(response.status, 403)
                self.assertEqual(self.lab.errors, ["proxy credentials reached an origin"])
                self.assertNotIn("must-not-be-logged", response.text or "")

    async def send(self, first, kind="http", auth=b""):
        data = first + b"\r\n" + auth + b"\r\n"
        r = asyncio.StreamReader()
        r.feed_data(data)
        r.feed_eof()
        w = Mock(drain=AsyncMock())
        with patch.object(asyncio, "open_connection", new=AsyncMock()) as dial:
            await self.control.handle(r, w, kind)
            dial.assert_not_awaited()
        self.assertFalse(self.control.tunnels)
        self.assertFalse(self.control.routes)
        w.close.assert_called_once()

    async def test_no_generic_forwarding_or_unowned_tls_target(self):
        for payload in [b"CONNECT stranger.invalid:38574 HTTP/1.1", b"CONNECT 127.0.0.1:38574 HTTP/1.1",
                        b"CONNECT owned.example.org:80 HTTP/1.1", b"CONNECT host@owned.example.org:38574 HTTP/1.1",
                        b"GET http://owned.example.org:38574/ HTTP/1.1"]:
            await self.send(payload)
        self.assertEqual(self.control.connects, ["unrelated"] * 3)

    async def test_refusal_and_bad_credentials_are_independent(self):
        request = b"CONNECT owned.example.org:38574 HTTP/1.1"
        await self.send(request, "auth")
        await self.send(request, "auth", b"Proxy-Authorization: Basic YTpi\r\n")
        self.control.refuse = True
        await self.send(request, "auth", b"Proxy-Authorization: " + self.control.credentials + b"\r\n")
        self.assertEqual(self.control.connects, ["challenge", "bad-password", "refused"])
        self.assertFalse(self.lab.errors)

    async def test_socks5_does_not_accept_udp_or_unowned_peers(self):
        for op in (3, 1):
            await self.send(b"\x05\x01\x00\x05" + bytes([op]) + b"\x00\x01\x7f\x00\x00\x01\x01\xbb", "socks")
        self.assertEqual(self.control.connects, ["unrelated"])
        self.assertFalse(self.lab.errors)


class RunnerTrustTests(unittest.TestCase):
    def test_only_signed_and_unsigned_crypt_e_not_found_indicate_absence(self):
        from qa_ui_auto.fixtures.browser_compat.runner_trust import absent_root
        for value in (-2146885628, 0x80092004):
            self.assertTrue(absent_root(value))
        for value in (0, 5, -2146885627, 0x80070005):
            self.assertFalse(absent_root(value))

    def test_mac_runner_retains_only_the_case_root_and_never_writes_a_keychain(self):
        import hashlib
        import ssl
        from qa_ui_auto.fixtures.browser_compat import runner_trust as runner
        from qa_ui_auto.fixtures.browser_compat import macos_trust
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            folder = root / "19"
            folder.mkdir()
            token = "a4" * 8
            cert, _, _, _ = access.certificates(folder, token + ".bv3.example.org")
            digest = hashlib.sha256(ssl.PEM_cert_to_DER_cert(cert.read_text())).hexdigest().upper()
            (folder / "identity.json").write_text(json.dumps(dict(token=token, files=runner.digest(folder))))
            with patch.object(runner, "location", return_value=(root, (19,))), patch.object(
                    runner, "SYSTEM_NAME", "Darwin"), patch.object(runner, "command", return_value="") as run:
                with self.assertRaises(StepError):
                    runner.mac_root(root / "other.pem", digest, "add")
                run.assert_not_called()
                self.assertFalse(runner.mac_root(cert, digest, "present"))
                runner.mac_root(cert, digest, "add")
                self.assertTrue(runner.mac_root(cert, digest, "present"))
                with self.assertRaises(StepError):
                    runner.mac_root(cert, "F0" * 32, "remove")
                run.return_value = "SHA-256 hash: " + digest
                with self.assertRaises(StepError):
                    runner.mac_root(cert, digest, "remove")
                self.assertTrue((folder / macos_trust.FILE).is_file())
                run.return_value = ""
                runner.mac_root(cert, digest, "remove")
                self.assertFalse((folder / macos_trust.FILE).exists())
                self.assertFalse(runner.mac_root(cert, digest, "present"))
                self.assertTrue(run.call_args_list)
                for call in run.call_args_list:
                    self.assertEqual(call.args, ("/usr/bin/security", "find-certificate", "-a", "-Z",
                                                "/Library/Keychains/System.keychain"))

    def test_trust_is_limited_to_hosted_https_labs(self):
        from qa_ui_auto.fixtures.browser_compat import runner_trust as runner
        for group in ("diagnostic", "public", "rollback", "dock", "restricted"):
            with patch.object(runner, "hosted", return_value=True), patch.dict(
                    os.environ, {"QA_GROUP": group}, clear=True), self.assertRaises(StepError):
                runner.location()

    def test_noninteractive_preflight_checks_both_leafs_and_removes_only_the_owned_material(self):
        from qa_ui_auto.fixtures.browser_compat import runner_trust as runner
        from qa_ui_auto.fixtures.browser_compat.tls_probe import probe
        with tempfile.TemporaryDirectory() as temp:
            directory = Path(temp).resolve() / "owned"
            cert = directory / "5/test.pem"
            roots = set()

            def trust(file, action):
                self.assertEqual(file, cert)
                if action == "present":
                    return file in roots
                if action == "add":
                    roots.add(file)
                else:
                    roots.remove(file)

            def verify(folder, name):
                with patch.dict(os.environ, {"SSL_CERT_FILE": str(cert)}):
                    for good in (1, 0):
                        probe(folder, good, name)

            with patch.object(runner, "location", return_value=(directory, [5])), patch.object(
                    runner, "trust", side_effect=trust), patch.object(runner, "verify", side_effect=verify):
                runner.prepare()
                self.assertEqual(roots, {cert})
                runner.read(5)
                with self.assertRaises(StepError):
                    runner.read(4)
                (directory / "5/key-1.pem").write_bytes(b"replaced")
                with self.assertRaises(StepError):
                    runner.read(5)
                runner.cleanup()
                runner.cleanup()
                self.assertFalse(directory.exists() or roots)


class NavigationSocketTests(unittest.TestCase):
    def setUp(self):
        self.peer = route_socket.NavigationSocket()
        self.ws = AsyncMock(closed=False, close_code=None)
        self.transport = Mock()
        self.transport.is_closing.return_value = False
        self.first = dict(mount="same", document=1)
        self.next = dict(mount="same", document=2)
        self.lab = SimpleNamespace(perform=asyncio.run, channels={self.ws}, count=lambda _: 1)
        self.case = SimpleNamespace(lab=self.lab, record=Mock())

    def exchange(self, *messages):
        self.ws.__aiter__.return_value = [SimpleNamespace(data=value) for value in messages]
        asyncio.run(self.peer.exchange(self.ws, self.transport, "direct", "once"))

    def test_only_the_single_use_direct_socket_document_requires_discard(self):
        from qa_ui_auto.fixtures.browser_compat.lab import Lab

        async def cache(case, task, observe=True):
            obj = SimpleNamespace(case=SimpleNamespace(number=case), unique=0, token="once", service=None,
                                  access=SimpleNamespace(secure=True, origin=lambda *a, **k: "https://example.test"),
                                  options={task: {"observeHistory": observe}})
            response = await Lab.document(obj, task, None)
            return response.headers["Cache-Control"]

        for case in (2, 33):
            self.assertEqual(asyncio.run(cache(case, "direct")), "no-store")
            self.assertEqual(asyncio.run(cache(case, "direct", False)), "no-cache")
            for key in ("ipv4", "http", "socks", "repaired"):
                self.assertEqual(asyncio.run(cache(case, key)), "no-cache")
        self.assertEqual(asyncio.run(cache(34, "direct")), "no-cache")
        self.assertEqual(asyncio.run(cache(10, "cached")), "public, max-age=300")
        self.assertEqual(asyncio.run(cache(10, "no-store")), "no-store")

    def test_only_the_live_original_connection_can_report_pagehide_once(self):
        self.peer.page = self.first
        self.exchange("open-once", "cached-once")
        self.ws.send_str.assert_awaited_once_with("answer-once")
        self.ws.close.assert_not_called()
        self.assertEqual(self.peer.hidden, "persisted")
        for messages in (("cached-once",), ("open-once", "cached-other"),
                         ("open-once", "leaving-once", "cached-once"),
                         ("open-once", "open-once")):
            self.peer = route_socket.NavigationSocket()
            self.peer.page = self.first
            with self.subTest(messages=messages), self.assertRaises(StepError):
                self.exchange(*messages)
        self.peer = route_socket.NavigationSocket()
        with self.assertRaises(StepError):
            self.exchange("open-once", "cached-once")

    def test_persisted_pagehide_still_requires_a_real_peer_close_before_cleanup(self):
        self.peer.ws, self.peer.transport = self.ws, self.transport
        self.peer.answered = True
        asyncio.run(self.peer.opened(self.lab, self.first))
        self.peer.hidden = "persisted"
        with patch.object(route_socket, "until", side_effect=StepError("retained")) as wait, \
                self.assertRaisesRegex(StepError, "retained"):
            self.peer.departed(self.case, self.next)
        self.assertEqual(wait.call_args.args[-1], 8)
        name, proof = self.case.record.call_args.args
        self.assertEqual((name, proof["pagehide"], proof["original"], proof["closed"]),
                         ("direct-navigation-socket", "persisted", True, False))
        self.ws.close.assert_not_called()
        self.lab.channels.clear()
        with self.assertRaises(StepError):
            self.peer.departed(self.case, self.next)
        self.peer.finished = self.ws.closed = True
        self.ws.close_code = 1001
        self.peer.departed(self.case, self.next)
        for bad in [self.first, dict(mount="other", document=2)]:
            with self.assertRaises(StepError):
                self.peer.departed(self.case, bad)
        self.lab.count = lambda _: 2
        with self.assertRaises(StepError):
            self.peer.departed(self.case, self.next)


if __name__ == "__main__":
    unittest.main()
