"""Contract checks with inert zip entries and an in-memory ACL adapter."""
import hashlib
import io
import os
from pathlib import Path
import stat
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch
import zipfile

sys.path.insert(0, str(Path(__file__).resolve().parent))
import windows_chrome_install as install


def payload(extra=None):
    data = io.BytesIO()
    with zipfile.ZipFile(data, "w") as package:
        files = [(f"chrome-win64/{key}", stat.S_IFREG << 16)
                 for key in ("chrome.exe", "chrome.dll", "locales/en-US.pak")]
        if extra:
            files.append(extra)
        for name, attributes in files:
            entry = zipfile.ZipInfo(name)
            entry.external_attr = attributes
            package.writestr(entry, b"test-only")
    raw = data.getvalue()
    if extra and "\\" in extra[0]:
        # ZipInfo normalizes backslashes on Windows before writing. Restore
        # the malformed name in both headers without changing their sizes.
        original = extra[0].encode("ascii")
        canonical = original.replace(b"\\", b"/")
        raw = raw.replace(canonical, original)
    return raw


class Acl(list):
    GetAceCount = list.__len__
    GetAce = list.__getitem__

    def AddAccessAllowedAceEx(self, revision, flags, mask, sid):
        assert revision == 2
        self.append(((0, flags), mask, sid))


class Security:
    SE_FILE_OBJECT = 1
    DACL_SECURITY_INFORMATION = 4
    ConvertStringSidToSid = ConvertSidToStringSid = str

    def __init__(self):
        self.edits = {}
        self.inherited = 0x1200A9

    def GetFileSecurity(self, name, what):
        path = Path(name)
        acl = Acl([((0, 3), 0x1F01FF, "originalOwner")])
        if path in self.edits:
            acl = self.edits[path]
        elif any(folder in self.edits for folder in path.parents) and self.inherited:
            for sid in install.INSTALL_CAPABILITIES:
                acl.append(((0, 19 if path.is_dir() else 16), self.inherited, sid))
        return SimpleNamespace(GetSecurityDescriptorDacl=lambda: acl)

    def SetNamedSecurityInfo(self, name, kind, what, owner, group, acl, sacl):
        assert (kind, what, owner, group, sacl) == (1, 4, None, None, None)
        path = Path(name)
        assert not list(path.iterdir())
        self.edits[path] = acl


class WindowsChromeInstallationTests(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.base = Path(work.name).resolve(strict=True)
        self.env = dict(GITHUB_ACTIONS="true", RUNNER_ENVIRONMENT="github-hosted", RUNNER_ARCH="X64",
                        RUNNER_OS="Windows", QA_GROUP="stock", RUNNER_TEMP=str(self.base))
        self.archive = self.base / "tao-verified-sdk" / "chrome-win64.zip"
        self.archive.parent.mkdir()
        self.archive.write_bytes(payload())
        self.target = self.base / "tao-origin-12345678" / "reference"
        self.target.parent.mkdir()
        self.security = Security()

    def test_scoped_to_disposable_stock_probe_and_both_comparison_groups(self):
        campaign = self.base / "browser-qa-aabb_ccd" / "chrome"
        campaign.parent.mkdir()
        install.validate_scope(self.archive, self.target, self.env, self.base)
        for group in ("controlled", "stock"):
            install.validate_scope(self.archive, campaign, dict(self.env, QA_GROUP=group), self.base)
        for key, value in (("GITHUB_ACTIONS", ""), ("RUNNER_ENVIRONMENT", "self-hosted"),
                           ("RUNNER_OS", "Linux"), ("RUNNER_ARCH", "ARM64"), ("QA_GROUP", "controlled"),
                           ("QA_GROUP", "public"), ("QA_GROUP", "media"), ("QA_GROUP", "diagnostic"),
                           ("TAOMNI_QA_BROWSER_PUBLIC", "1"), ("TAOMNI_QA_BROWSER_DIAGNOSTIC", "1"),
                           ("TAOMNI_QA_BROWSER_CHROME", "inherited")):
            with self.subTest(key=key, value=value), self.assertRaises(RuntimeError):
                install.validate_scope(self.archive, self.target, dict(self.env, **{key: value}), self.base)
        self.target.mkdir()
        for invalid in (self.target, campaign.parent / "profile", self.base / "reference"):
            with self.assertRaises(RuntimeError):
                install.validate_scope(self.archive, invalid, self.env, self.base)

    def test_public_h3_has_a_fresh_installation_and_never_an_origin_probe(self):
        campaign = self.base / "browser-qa-aabb_ccd" / "chrome"
        campaign.parent.mkdir()
        env = dict(self.env, QA_GROUP="public-h3", GITHUB_EVENT_NAME="workflow_dispatch")
        install.validate_scope(self.archive, campaign, env, self.base)
        with self.assertRaises(RuntimeError):
            install.validate_scope(self.archive, self.target, env, self.base)
        for key in ("GITHUB_EVENT_NAME", "TAOMNI_QA_BROWSER_PUBLIC", "TAOMNI_QA_BROWSER_LAB",
                    "TAOMNI_QA_BROWSER_CHROME", "TAOMNI_QA_BROWSER_DIAGNOSTIC", "TAOMNI_QA_BROWSER_ETW",
                    "TAOMNI_CEF_WEB_COMPARISON", "TAOMNI_CEF_DATAGRAM_AUTHORITIES"):
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                install.validate_scope(self.archive, campaign, {**env, key: "other"}, self.base)

    def test_exact_archive_and_minimum_inherited_read_execute_only(self):
        data = self.archive.read_bytes()
        pin = (len(data), hashlib.sha256(data).hexdigest())
        for wrong in ((pin[0], "0" * 64), (pin[0] - 1, pin[1])):
            with self.assertRaises(RuntimeError):
                install.verified_package(self.archive, wrong)
        with install.verified_package(self.archive, pin) as package:
            self.archive.write_bytes(b"substituted")
            install.unpack(package, self.target, self.security)
        root = self.target / "chrome-win64"
        self.assertEqual((root / "chrome.dll").read_bytes(), b"test-only")
        self.assertEqual(set(self.security.edits), {root})
        self.assertEqual(len(install.INSTALL_CAPABILITIES), 2)
        self.assertEqual(self.security.edits[root], [
            ((0, 3), 0x1F01FF, "originalOwner"),
            *[((0, 3), 0x1200A9, sid) for sid in install.INSTALL_CAPABILITIES],
        ])
        for mask in (0, 0x120089, 0x1F01FF):
            with self.subTest(mask=mask), zipfile.ZipFile(io.BytesIO(data)) as package:
                self.security.inherited = mask
                with self.assertRaises(RuntimeError):
                    install.unpack(package, self.base / f"other-{mask}", self.security)

    def test_reject_escaped_or_special_entries_before_touching_acl(self):
        regular = stat.S_IFREG << 16
        for item in (("outside", regular), ("../escape", regular), ("chrome-win64/../out", regular),
                     ("chrome-win64/x:ads", regular), ("chrome-win64/AUX.dll", regular),
                     ("chrome-win64/CHROME.exe", regular), ("chrome-win64/real\\link", regular),
                     ("chrome-win64/junction", regular | stat.FILE_ATTRIBUTE_REPARSE_POINT),
                     ("chrome-win64/link", stat.S_IFLNK << 16)):
            with self.subTest(item=item), zipfile.ZipFile(io.BytesIO(payload(item))) as package:
                self.assertEqual(package.infolist()[-1].orig_filename, item[0])
                with self.assertRaises(RuntimeError):
                    install.unpack(package, self.target, self.security)
            self.assertFalse(self.target.exists())
        self.assertEqual(self.security.edits, {})

    def test_hardlink_junction_and_nonempty_tree_are_ineligible(self):
        os.link(self.archive, self.base / "alias")
        with self.assertRaises(RuntimeError):
            install.validate_scope(self.archive, self.target, self.env, self.base)
        junction = SimpleNamespace(st_mode=stat.S_IFDIR, st_file_attributes=0x400)
        with patch.object(Path, "lstat", return_value=junction), self.assertRaises(RuntimeError):
            install.ordinary(self.target.parent, True)
        with self.assertRaises(RuntimeError):
            install.grant_empty_root(self.security, self.base)
        self.assertFalse(self.security.edits)

    @unittest.skipIf(os.name == "nt", "no symbolic-link privilege required on hosted Windows")
    def test_linked_ancestor_is_rejected(self):
        (self.base / "linked").symlink_to(self.target.parent)
        with self.assertRaises(RuntimeError):
            install.ordinary(self.base / "linked", True)
