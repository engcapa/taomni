"""Exercise the local forward proxy against a disposable, owned origin."""
import base64
import http.client
import json
import socket
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import Mock
from urllib.parse import urlsplit

from qa_ui_auto.fixtures.browser_forward_proxy import BrowserForwardProxy
from qa_ui_auto.fixtures.browser_http import BrowserServers
from qa_ui_auto.fixtures.browser_proxy_auth import ACCOUNT, PASSWORD


class DisconnectedRequestTests(unittest.TestCase):
    def test_peer_reset_is_eof_only_before_the_next_request_line(self):
        class Reader:
            def handle_one_request(self):
                if self.command_received:
                    self.raw_requestline = b"GET / HTTP/1.1"
                raise self.error

        class Proxy(BrowserForwardProxy, Reader):
            pass

        for error in [ConnectionResetError(), ConnectionAbortedError(), TimeoutError(), OSError()]:
            for received in [True, False]:
                with self.subTest(error=type(error), received=received):
                    proxy = Proxy()
                    # A preceding CONNECT must not be confused with this read.
                    proxy.raw_requestline = b"CONNECT previous"
                    proxy.command_received, proxy.error = received, error
                    if received or not isinstance(error, (ConnectionResetError, ConnectionAbortedError)):
                        with self.assertRaises(type(error)):
                            proxy.handle_one_request()
                    else:
                        proxy.handle_one_request()
                        self.assertTrue(proxy.close_connection)


class RefusedTunnelTests(unittest.TestCase):
    def refused(self, error):
        proxy = BrowserForwardProxy()
        proxy.role = "app"
        proxy.path = "outside.invalid:443"
        proxy.owner = Mock(origin="http://127.0.0.1:10999")
        proxy.send_error = Mock(side_effect=error)
        proxy.send_response_only = Mock()
        return proxy

    def test_a_closed_peer_cannot_turn_a_refusal_into_a_tunnel_or_leak_the_target(self):
        for error in (ConnectionAbortedError(), ConnectionResetError(), BrokenPipeError(), None):
            with self.subTest(error=type(error)):
                proxy = self.refused(error)
                proxy.do_CONNECT()
                proxy.send_error.assert_called_once_with(403)
                proxy.owner.record.assert_called_once_with("connect-refused", server="app", role="proxy")
                proxy.send_response_only.assert_not_called()
                self.assertTrue(proxy.close_connection)
                self.assertIsNone(proxy.connected_origin)

    def test_timeout_and_other_write_failures_remain_errors(self):
        for error in (TimeoutError(), OSError()):
            with self.subTest(error=type(error)), self.assertRaises(type(error)):
                self.refused(error).do_CONNECT()


class BrowserForwardProxyTests(unittest.TestCase):
    def setUp(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.servers = BrowserServers(Path(root.name), "fixture-test")
        self.addCleanup(self.servers.close)

    def client(self):
        client = http.client.HTTPConnection("127.0.0.1", self.servers.proxy_ports["app"], timeout=5)
        self.addCleanup(client.close)
        return client

    def test_custom_proxy_requires_its_synthetic_pair_and_records_no_values(self):
        self.check_custom_proxy_auth()

    def check_custom_proxy_auth(self):
        self.servers.custom_proxy_auth_required = True
        expected = "Basic " + base64.b64encode(f"{ACCOUNT}:{PASSWORD}".encode()).decode()
        for method in ("GET", "CONNECT"):
            target = self.servers.origin + "/a" if method == "GET" else urlsplit(self.servers.origin).netloc
            for supplied, status in [("Basic not-our-fixture", 407), (expected, 200)]:
                with self.subTest(method=method, status=status):
                    c = http.client.HTTPConnection("127.0.0.1", self.servers.proxy_ports["custom"], timeout=4)
                    self.addCleanup(c.close)
                    c.request(method, target, headers={"Proxy-Authorization": supplied})
                    response = c.getresponse()
                    self.assertEqual(response.status, status)
                    if status == 407:
                        self.assertEqual(response.getheader("Proxy-Authenticate"), 'Basic realm="owned-qa-proxy"')
                    c.close()
        raw = self.servers.log.read_text()
        events = [json.loads(line) for line in raw.splitlines()]
        for outcome in ("proxy-auth-accepted", "proxy-auth-denied"):
            self.assertEqual(sum(e["event"] == outcome for e in events), 2)
        self.assertEqual(sum(e["event"] == "request" and e.get("role") == "origin" for e in events), 1)
        for private in [expected, ACCOUNT, PASSWORD, "not-our-fixture"]:
            self.assertNotIn(private, raw)

    def test_named_origin_auth_still_requires_the_custom_proxy(self):
        self.servers.origin = f"http://qa-{'a' * 32}.test:{self.servers.origin_port}"
        self.check_custom_proxy_auth()

    def test_auth_fixture_records_but_never_serves_probe_content_to_a_direct_client(self):
        self.servers.custom_proxy_auth_required = True
        client = http.client.HTTPConnection("127.0.0.1", self.servers.origin_port, timeout=5)
        self.addCleanup(client.close)
        client.request("GET", "/probe-page?tag=contained")
        response = client.getresponse()
        self.assertEqual(response.status, 403)
        self.assertEqual(response.getheader("Content-Type"), "text/plain")
        self.assertEqual(response.read(), b"Selected route required.")
        rows = [json.loads(line) for line in self.servers.log.read_text().splitlines()]
        original = [r for r in rows if r["event"] == "request"]
        self.assertEqual([(r["role"], r["via"], r["path"], r["status"]) for r in original],
                         [("origin", "direct", "/probe-page", 403)])
        self.assertFalse(any(r["event"].startswith("proxy-auth-") for r in rows))

    def test_connect_and_absolute_form_requests_are_attributed_by_both_listeners(self):
        for tunnel in [True, False]:
            with self.subTest(tunnel=tunnel):
                client = self.client()
                path = "/probe?tag=sample"
                if tunnel:
                    client.set_tunnel("127.0.0.1", self.servers.origin_port)
                else:
                    path = self.servers.origin + path
                client.request("GET", path, headers={"Host": urlsplit(self.servers.origin).netloc})
                response = client.getresponse()
                self.assertEqual(response.status, 200)
                response.read()
        events = [json.loads(line) for line in self.servers.log.read_text().splitlines()]
        self.assertEqual(len([row for row in events if row["event"] == "connect"]), 1)
        for role in ("proxy", "origin"):
            self.assertEqual(len([row for row in events if row["event"] == "request"
                                  and row["role"] == role and row["via"] == "app"
                                  and row["tag"] == "sample"]), 2)

    def test_rejects_another_authority_before_or_after_connect(self):
        client = self.client()
        client.request("CONNECT", "other.invalid:1234")
        self.assertEqual(client.getresponse().status, 403)
        client = self.client()
        client.set_tunnel("127.0.0.1", self.servers.origin_port)
        client.request("GET", "/probe", headers={"Host": "other.invalid"})
        self.assertEqual(client.getresponse().status, 403)
        self.assertNotIn('"role": "origin"', self.servers.log.read_text())

    def test_socks5_tunnel_forwards_only_this_fixture_origin(self):
        self.servers.route_proxy_kind = "socks5"
        self.servers.origin = f"http://qa-{'a' * 32}.local:{self.servers.origin_port}"

        def receive(sock: socket.socket, size: int) -> bytes:
            # Winsock rejects MSG_WAITALL on sockets with a Python timeout.
            data = bytearray()
            while len(data) < size:
                chunk = sock.recv(size - len(data))
                self.assertTrue(chunk, "SOCKS5 response ended early")
                data.extend(chunk)
            return bytes(data)

        def handshake(authority: str) -> socket.socket:
            sock = socket.create_connection(("127.0.0.1", self.servers.proxy_ports["app"]), timeout=5)
            self.addCleanup(sock.close)
            sock.sendall(b"\x05\x01\x00")
            self.assertEqual(receive(sock, 2), b"\x05\x00")
            host, port = authority.rsplit(":", 1)
            host_bytes = host.encode("ascii")
            sock.sendall(b"\x05\x01\x00\x03" + bytes([len(host_bytes)]) + host_bytes
                         + int(port).to_bytes(2, "big"))
            return sock

        sock = handshake(urlsplit(self.servers.origin).netloc)
        self.assertEqual(receive(sock, 10), b"\x05\x00\x00\x01\x00\x00\x00\x00\x00\x00")
        sock.sendall(b"GET /probe?tag=socks HTTP/1.1\r\nHost: "
                     + urlsplit(self.servers.origin).netloc.encode() + b"\r\nConnection: close\r\n\r\n")
        response = b""
        while chunk := sock.recv(4096):
            response += chunk
        self.assertIn(b"HTTP/1.1 200", response)
        events = [json.loads(line) for line in self.servers.log.read_text().splitlines()]
        for role in ("proxy", "origin"):
            self.assertEqual(len([row for row in events if row["event"] == "request"
                                  and row["role"] == role and row["via"] == "app"
                                  and row["tag"] == "socks"]), 1)
        denied = handshake("other.invalid:1234")
        self.assertEqual(receive(denied, 2), b"\x05\x02")


class BrowserRouteOriginTests(unittest.TestCase):
    def test_local_macos_uses_a_temporary_local_only_record_without_changing_hosts(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_route_origin as origin
        ctx = SimpleNamespace(case_id="TC-BROWSER-006")
        servers = SimpleNamespace(origin="http://127.0.0.1:8000", origin_port=8000, route_proxy_kind="http")
        with patch.object(origin.platform, "system", return_value="Darwin"), \
                patch.object(origin.subprocess, "run") as run, \
                patch.object(origin.subprocess, "Popen") as start, \
                patch.object(origin.socket, "getaddrinfo", return_value=[(0,0,0,0,("127.0.0.1",0))]), \
                patch.dict(origin.os.environ, {"GITHUB_ACTIONS": "false", "RUNNER_ENVIRONMENT": ""}):
            start.return_value.poll.return_value = None
            origin.configure_origin(ctx, servers)
            self.assertEqual(servers.route_proxy_kind, "socks5")
            name = ctx.browser_site_loopback_alias
            self.assertRegex(name, r"^qa-[a-f0-9]{32}\.local$")
            self.assertEqual(servers.origin, f"http://{name}:8000")
            self.assertEqual(start.call_args.args[0], [
                "/usr/bin/dns-sd", "-lo", "-P", name.split(".")[0], "_http._tcp", "local",
                "8000", name + ".", "127.0.0.1",
            ])
            origin.restore_origin(ctx)
            start.return_value.terminate.assert_called_once()
            start.return_value.wait.assert_called_once_with(timeout=5)
            self.assertFalse(hasattr(ctx, "browser_site_loopback_alias"))
            self.assertFalse(hasattr(ctx, "browser_site_dns"))
            run.assert_not_called()

    def test_local_alias_rejects_mixed_addresses_and_can_be_cleaned_up(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_route_origin as origin
        ctx = SimpleNamespace()
        with patch.object(origin.subprocess, "Popen") as start, \
                patch.object(origin.socket, "getaddrinfo", return_value=[
                    (0, 0, 0, 0, ("127.0.0.1", 0)), (0, 0, 0, 0, ("192.0.2.1", 0)),
                ]):
            start.return_value.poll.return_value = None
            with self.assertRaisesRegex(RuntimeError, "loopback-only"):
                origin._local_alias(ctx, 8000)
            origin.restore_origin(ctx)
            start.return_value.terminate.assert_called_once()

    def test_hosted_macos_route_case_uses_hosts_alias_and_restores_it(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_route_origin as origin
        ctx = SimpleNamespace(case_id="TC-BROWSER-006")
        servers = SimpleNamespace(origin="http://127.0.0.1:8000", origin_port=8000, route_proxy_kind="http")
        with patch.object(origin.platform, "system", return_value="Darwin"), \
                patch.object(origin.subprocess, "run") as run, \
                patch.object(origin.socket, "getaddrinfo", return_value=[(0,0,0,0,("127.0.0.1",0))]), \
                patch.dict(origin.os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "self-hosted"}):
            for case in ("006", "046", "075", "076"):
                with self.subTest(case=case):
                    ctx.case_id = "TC-BROWSER-" + case
                    origin.os.environ["RUNNER_ENVIRONMENT"] = "self-hosted"
                    origin.configure_origin(ctx, servers)
                    run.assert_not_called()
                    origin.os.environ["RUNNER_ENVIRONMENT"] = "github-hosted"
                    origin.configure_origin(ctx, servers)
                    self.assertEqual(servers.route_proxy_kind, "http")
                    name = ctx.browser_site_loopback_alias
                    self.assertRegex(name, r"^qa-[a-f0-9]{32}\.test$")
                    self.assertEqual(servers.origin, f"http://{name}:8000")
                    with patch.object(Path, "read_text", return_value=run.call_args.kwargs["input"]):
                        origin.restore_origin(ctx)
                    self.assertEqual(run.call_count, 2)
                    self.assertFalse(hasattr(ctx, "browser_site_loopback_alias"))
                    run.reset_mock()
            ctx.case_id = "TC-BROWSER-052"
            origin.configure_origin(ctx, servers)
            run.assert_not_called()

    def test_route_origin_fixture_leaves_numeric_origins_unchanged(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_route_origin as origin
        for case_id, system in [("TC-BROWSER-006", "Linux"), ("TC-BROWSER-057", "Windows"),
                                ("TC-BROWSER-001", "Darwin")]:
            with self.subTest(case_id=case_id, system=system):
                ctx = SimpleNamespace(case_id=case_id)
                servers = SimpleNamespace(origin="http://127.0.0.1:8000", origin_port=8000, route_proxy_kind="http")
                with patch.object(origin.platform, "system", return_value=system), \
                        patch.object(origin.subprocess, "run") as run, \
                        patch.dict(origin.os.environ, {"GITHUB_ACTIONS": "true", "RUNNER_ENVIRONMENT": "github-hosted"}):
                    origin.configure_origin(ctx, servers)
                    run.assert_not_called()
                    self.assertEqual(servers.route_proxy_kind, "http")
                    self.assertEqual(servers.origin, "http://127.0.0.1:8000")
                    self.assertFalse(hasattr(ctx, "browser_site_loopback_alias"))

    def test_leave_requires_the_exact_active_fixture_origin(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto import browser_leave
        from qa_ui_auto.native_steps import NativeStepContext
        name = "qa-" + "1" * 32 + ".test"
        url = f"http://{name}:8000"
        servers = SimpleNamespace(origin=url, origin_port=8000)
        fixture = SimpleNamespace(browser_site_loopback_alias=name, browser_site_servers=servers)
        ctx = NativeStepContext(None, Path("."), {}, fixture_context=fixture)
        manifest = {"mode": "native", "origin": url}
        with patch.object(browser_leave.platform, "system", return_value="Darwin"), \
                patch.object(browser_leave, "_read_manifest", return_value=manifest):
            self.assertEqual(browser_leave.controlled_origin(ctx), url)
            for field, value in [("origin", url + "1"), ("origin", url + "/"),
                                 ("origin", "http://other.test:8000"), ("mode", "browser")]:
                with patch.dict(manifest, {field: value}), self.assertRaises(browser_leave.StepError):
                    browser_leave.controlled_origin(ctx)
            for key, value in [("origin", url + "1"), ("origin_port", 9000)]:
                with patch.object(servers, key, value), self.assertRaises(browser_leave.StepError):
                    browser_leave.controlled_origin(ctx)
            del fixture.browser_site_loopback_alias
            with self.assertRaises(browser_leave.StepError):
                browser_leave.controlled_origin(ctx)
        local_name = "qa-" + "2" * 32 + ".local"
        local_url = f"http://{local_name}:8000"
        local_servers = SimpleNamespace(origin=local_url, origin_port=8000)
        local_fixture = SimpleNamespace(browser_site_loopback_alias=local_name, browser_site_servers=local_servers)
        local_ctx = NativeStepContext(None, Path("."), {}, fixture_context=local_fixture)
        with patch.object(browser_leave, "_read_manifest", return_value={"mode": "native", "origin": local_url}), \
                patch.object(browser_leave.platform, "system", return_value="Darwin"):
            self.assertEqual(browser_leave.controlled_origin(local_ctx), local_url)


class BrowserSystemProxyLinuxTests(unittest.TestCase):
    def test_forwards_to_loopback_origin_host_127_0_0_2(self):
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        servers = BrowserServers(Path(root.name), "fixture-test", origin_host="127.0.0.2")
        self.addCleanup(servers.close)
        self.assertTrue(servers.origin.startswith("http://127.0.0.2:"))
        self.assertTrue(servers.proxy_origins["app"].startswith("http://127.0.0.1:"))
        client = http.client.HTTPConnection("127.0.0.1", servers.proxy_ports["app"], timeout=5)
        self.addCleanup(client.close)
        client.request("GET", f"{servers.origin}/probe?tag=v2", headers={"Host": f"127.0.0.2:{servers.origin_port}"})
        response = client.getresponse()
        self.assertEqual(response.status, 200)
        response.read()
        events = [json.loads(line) for line in servers.log.read_text().splitlines()]
        for role in ("proxy", "origin"):
            self.assertEqual(len([row for row in events if row["event"] == "request"
                                  and row["role"] == role and row["via"] == "app"
                                  and row["tag"] == "v2"]), 1)

    def test_sets_and_restores_no_proxy_only_on_linux(self):
        import os
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto.fixtures import browser_system_proxy as fixture
        root = TemporaryDirectory()
        self.addCleanup(root.cleanup)
        servers = SimpleNamespace(proxy_origins={"system": "http://127.0.0.1:45678"})
        ctx = SimpleNamespace(
            cfg={"app": {"mode": "native"}},
            case={"fixtures": ["browser_site", "browser_system_proxy"]},
            case_dir=Path(root.name),
            browser_site_servers=servers,
            values={},
        )
        with patch.object(fixture.platform, "system", return_value="Linux"), \
                patch.dict(os.environ, {"NO_PROXY": "corp.internal", "no_proxy": "corp.internal"}, clear=False):
            fixture.setup(ctx)
            self.assertEqual(os.environ["NO_PROXY"], "127.0.0.1")
            self.assertEqual(os.environ["no_proxy"], "127.0.0.1")
            self.assertEqual(os.environ["HTTP_PROXY"], "http://127.0.0.1:45678")
            self.assertEqual(os.environ["ALL_PROXY"], "http://127.0.0.1:45678")
            fixture.teardown(ctx)
            self.assertEqual(os.environ["NO_PROXY"], "corp.internal")
            self.assertEqual(os.environ["no_proxy"], "corp.internal")
        with patch.object(fixture.platform, "system", return_value="Darwin"), \
                patch.dict(os.environ, {"NO_PROXY": "corp.internal", "no_proxy": "corp.internal"}, clear=False):
            fixture.setup(ctx)
            self.assertEqual(os.environ["NO_PROXY"], "corp.internal")
            self.assertEqual(os.environ["no_proxy"], "corp.internal")
            fixture.teardown(ctx)

    def test_leave_accepts_linux_127_0_0_2_fixture_origin_only_when_bound(self):
        from types import SimpleNamespace
        from unittest.mock import patch
        from qa_ui_auto import browser_leave
        from qa_ui_auto.native_steps import NativeStepContext
        url = "http://127.0.0.2:8000"
        servers = SimpleNamespace(origin=url, origin_port=8000, origin_host="127.0.0.2")
        fixture = SimpleNamespace(browser_site_servers=servers)
        ctx = NativeStepContext(None, Path("."), {}, fixture_context=fixture)
        manifest = {"mode": "native", "origin": url}
        with patch.object(browser_leave, "_read_manifest", return_value=manifest), \
                patch.object(browser_leave.platform, "system", return_value="Linux"):
            self.assertEqual(browser_leave.controlled_origin(ctx), url)
            with patch.object(servers, "origin_host", "127.0.0.1"), \
                    self.assertRaises(browser_leave.StepError):
                browser_leave.controlled_origin(ctx)
        with patch.object(browser_leave, "_read_manifest", return_value=manifest), \
                patch.object(browser_leave.platform, "system", return_value="Darwin"), \
                self.assertRaises(browser_leave.StepError):
            browser_leave.controlled_origin(ctx)
