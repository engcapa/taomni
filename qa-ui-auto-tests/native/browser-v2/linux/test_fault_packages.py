"""The signed negative controls differ from a healthy update in one intended way."""
import hashlib
import json
from pathlib import Path
import stat
from tempfile import TemporaryDirectory
import unittest
import zipfile

from build_candidate import Candidate, file_record
from distribution import canonical
from fault_packages import FAULTS, LINK, write_payload
from fault_records import PINS, SCHEMA, check_denial, verify_matrix
from installer_binary import PREFIX
from receipt_replay import ARCHIVE, BASE_SHA, NEXT_SHA
from runtime_image import CLIENT, HOST
from signed_package import NEXT, REVIEWED, VERSION, manifest


class FaultImages(unittest.TestCase):
    def test_only_the_selected_entry_changes_and_checksums_follow_the_signed_bytes(self):
        with TemporaryDirectory() as folder:
            home = Path(folder)
            runtime = home / "runtime"
            runtime.mkdir()
            files = {}
            for name in (HOST, CLIENT, "libcef.so", "CREDITS.html", "resources.pak", "locales/test"):
                path = runtime / name
                path.parent.mkdir(exist_ok=True)
                path.write_bytes(b"\x7fELF" + bytes(14) + b"\x3e\0" + bytes(55))
                files[name] = file_record(path)
            candidate = Candidate(home, {"files": files})
            for name, fault in FAULTS.items():
                path = home / name
                with self.subTest(name=name):
                    write_payload(candidate, path, fault)
                    with zipfile.ZipFile(path) as package:
                        self.assertEqual(json.loads(package.read("module.json")), manifest(NEXT))
                        inventory = canonical(candidate.record)
                        if name == "inventory-change":
                            inventory += b"\n"
                        self.assertEqual(package.read("qa-inventory.json"), inventory)
                        for key in files:
                            entry = "runtime/" + key
                            if key == fault.target and fault.operation == "omit":
                                self.assertNotIn(entry, package.namelist())
                                continue
                            # Read from the ZIP only. No filesystem links are created.
                            actual = package.read(entry)
                            expected = (runtime / key).read_bytes()
                            mode = stat.S_IFREG | (0o700 if key in (HOST, CLIENT) else 0o600)
                            if key == fault.target:
                                if name == "linked-client":
                                    expected = LINK
                                    mode = stat.S_IFLNK | 0o700
                                elif name == "client-mode":
                                    mode = stat.S_IFREG | 0o600
                                elif name.endswith("-machine"):
                                    expected = expected[:18] + b"\xb7\0" + expected[20:]
                                elif name == "resource-content":
                                    expected = b"\x7e" + expected[1:]
                            self.assertEqual(actual, expected)
                            self.assertEqual(package.getinfo(entry).external_attr >> 16, mode)
                            self.assertIn(hashlib.sha256(actual).hexdigest() + "  " + entry + "\n",
                                          package.read("SHA256SUMS").decode())
                self.assertEqual({key: file_record(runtime / key) for key in files}, files)

    def test_denial_log_needs_one_exact_fixture_refusal_and_success(self):
        sha = "5"*64
        reason = "file-content"
        line = f"test {PREFIX}faults::reject_signed_update ... TAOMNI_CEF_QA_UPDATE_DENIED {reason} {sha}"
        log = f"running 1 test\n{line}\nok\ntest result: ok. 1 passed; 0 failed; 0 ignored;\n"
        check_denial(log, sha, reason)
        for text in (log*2, log.replace(sha, sha.upper()+"F"), log.replace(reason, "missing-entry"),
                     log.replace("reject_signed_update", "install_signed_candidate"),
                     log.replace("1 passed", "0 passed"), log + "TAOMNI_CEF_QA_EXTRA\n"):
            with self.assertRaises(ValueError):
                check_denial(text, sha, reason)


def sample():
    first = "a"*64
    denials = [
        dict(case=case, bytes=size, sha256=digest,
             comment="0"*64 if case == "wrong-comment" else digest,
             refusal=FAULTS[case].refusal, envelopeSha256=f"{index+10:064x}",
             pointer=first, retained=True)
        for index, (case, (size, digest)) in enumerate(PINS.items())
    ]
    return dict(schema=SCHEMA, inventory=REVIEWED, platform="x86_64", stage="complete",
                qaPublicKeySha256="d"*64, launched=False, sandboxGatePassed=False, cleanup=True,
                initialPointer=first, restoredPointer="b"*64, restoredRuntime="linux-"+BASE_SHA[:20],
                retained=True, denials=denials, base=dict(version=VERSION, bytes=ARCHIVE,
                sha256=BASE_SHA, envelopeSha256="1"*64), update=dict(version=NEXT,
                bytes=ARCHIVE, sha256=NEXT_SHA, envelopeSha256="2"*64),
                updateResult=dict(rejected=["missing", "changed", "link"], rolledBack=NEXT_SHA))


class FaultReview(unittest.TestCase):
    def test_all_ten_pins_and_the_healthy_retry_are_required(self):
        self.assertEqual(list(PINS), list(FAULTS))
        self.assertEqual(len(PINS), 10)
        self.assertEqual(len(set(PINS.values())), 10)
        self.assertEqual(PINS["wrong-comment"], (ARCHIVE, NEXT_SHA))
        value = sample()
        verify_matrix(value)
        for key, invalid in (
            ("launched", True), ("cleanup", False), ("sandboxGatePassed", True),
            ("restoredPointer", value["initialPointer"]), ("restoredRuntime", NEXT_SHA),
            ("retained", False), ("denials", value["denials"][1:]),
            ("denials", value["denials"]*2), ("updateResult", dict(rejected=[], rolledBack=NEXT_SHA)),
        ):
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify_matrix({**value, key: invalid})

    def test_missing_misclassified_or_reused_refusals_do_not_count(self):
        for index, case in enumerate(FAULTS):
            for key, invalid in (
                ("case", "unknown"), ("sha256", BASE_SHA), ("comment", BASE_SHA),
                ("refusal", "different"), ("bytes", 1), ("envelopeSha256", "2"*64),
                ("retained", 1), ("pointer", "d"*64),
            ):
                row = sample()
                row["denials"][index][key] = invalid
                with self.subTest(case=case, key=key), self.assertRaises(ValueError):
                    verify_matrix(row)
