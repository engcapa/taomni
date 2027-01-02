"""Offline tests for website interactions and the controlled HTTP receiver."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import unittest
from unittest.mock import AsyncMock, Mock, patch

import yaml

from native_build import ROOT
from qa_ui_auto.fixtures.browser_compat import required, web_interactions as web
from qa_ui_auto.fixtures.browser_compat.lab import Lab
from qa_ui_auto.steps import StepError


class WebInteractions(unittest.IsolatedAsyncioTestCase):
    def test_linux_picker_accepts_only_the_pre_namespace_image_on_the_same_seat(self):
        portal = Mock(pid=42)
        portal.exe.return_value = "/usr/libexec/xdg-desktop-portal-gtk"
        portal.uids.return_value = SimpleNamespace(real=1000)
        image = SimpleNamespace(st_dev=5, st_ino=10, st_ctime_ns=20)
        with (patch.dict(os.environ, {"TAOMNI_QA_BROWSER_FILE_PORTALS": "5:10:20"}),
              patch.object(web.os, "getuid", return_value=1000, create=True),
              patch.object(Path, "stat", return_value=image),
              patch.object(Path, "samefile", return_value=True) as same):
            self.assertTrue(web.file_portal(portal))
            for field in ("st_dev", "st_ino", "st_ctime_ns"):
                with patch.object(image, field, 999):
                    self.assertFalse(web.file_portal(portal))
            same.side_effect = [False, True, False]
            self.assertFalse(web.file_portal(portal))  # the running image differs
            self.assertFalse(web.file_portal(portal))  # the network namespace differs
            same.side_effect = None
            portal.uids.return_value = SimpleNamespace(real=2000)
            self.assertFalse(web.file_portal(portal))
            portal.uids.return_value = SimpleNamespace(real=1000)
            portal.exe.return_value = "/tmp/xdg-desktop-portal-gtk"
            self.assertFalse(web.file_portal(portal))

    def test_order_and_modes(self):
        for n in (21, 22, 23, 24):
            file, = (ROOT / "qa-ui-auto-tests/cases").glob(f"TC-BV2-COMPAT-{n:03}-*.testcase.yaml")
            data = yaml.safe_load(file.read_text(encoding="utf-8"))
            self.assertEqual(data["modes"], ["native"])
            self.assertEqual(set(data["native_platforms"]), {"Linux", "macOS", "Windows"})
            self.assertEqual(tuple(data["fixtures"]), required(n))
            phases = tuple(("!" if kind == "browser_compat_action" else "") + phase
                           for row in data["steps"] for kind, phase in row.items()
                           if kind in ("assert_browser_compat", "browser_compat_action"))
            self.assertEqual(phases, web.plan(n))
        with self.assertRaises(StepError):
            web.plan(25)

    def scenario(self, number):
        folder = TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        case = SimpleNamespace(number=number, owner=SimpleNamespace(values={}), case_dir=Path(folder.name))

        def local(c, *, secure, paths):
            lab = c.lab = Lab.__new__(Lab)
            lab.case, lab.paths, lab.token = c, set(), "disposable"
            lab.extensions, lab.rows = {}, []
            lab.access = SimpleNamespace(secure=secure, origin=lambda *a, **kw: "http://example.test:1234")
            for name in paths:
                lab.bind(name)
            return lab

        with patch.object(web, "Lab", local), patch.object(web, "Input"):
            web.prepare(case)
        self.assertEqual(case.origin, "http://example.test:1234")
        return case

    async def request(self, case, name, *, body=None, headers=None, route="direct"):
        lab = case.lab
        lab.rows.append({"task": name, "route": route})
        req = SimpleNamespace(match_info={"task": name}, headers=headers or {}, query_string="",
                              method="GET" if body is None else "POST", read=AsyncMock(return_value=body))
        return await lab.extensions[name](req, route)

    async def test_one_challenge_without_preemptive_or_proxy_credentials(self):
        case = self.scenario(22)
        self.assertEqual((await self.request(case, "restricted")).status, 401)
        self.assertFalse(case.logged_in)
        accepted = await self.request(case, "restricted", headers={"Authorization": web.AUTH})
        self.assertEqual(accepted.status, 302)
        self.assertEqual(accepted.headers["Location"], "members")
        self.assertTrue(case.logged_in)
        with self.assertRaises(StepError):
            await self.request(case, "restricted", headers={"Authorization": web.AUTH})
        for header in ("Authorization", "Proxy-Authorization"):
            with self.assertRaises(StepError):
                await self.request(self.scenario(22), "restricted", headers={header: web.AUTH})
        with self.assertRaises(StepError):
            await self.request(self.scenario(22), "members")

    async def test_upload_accepts_the_exact_disposable_selection_once(self):
        case = self.scenario(23)
        payload = case.upload.read_bytes()
        with self.assertRaises(StepError):
            await self.request(case, "submission", body=payload + b"!")
        self.assertFalse(case.uploaded)
        self.assertEqual((await self.request(case, "submission", body=payload)).status, 204)
        self.assertTrue(case.uploaded)
        with self.assertRaises(StepError):
            await self.request(case, "submission", body=payload)

    async def test_uninvited_or_redirected_location_is_an_error(self):
        case = self.scenario(24)
        self.assertTrue(case.updated.endswith("/address?station=east#bridge"))
        self.assertTrue(case.child.endswith("/map?station=west#lake"))
        for page in ("unsolicited", "map"):
            with self.assertRaises(StepError):
                await self.request(case, page)
        with self.assertRaises(StepError):
            await self.request(case, "address", route="proxy")
