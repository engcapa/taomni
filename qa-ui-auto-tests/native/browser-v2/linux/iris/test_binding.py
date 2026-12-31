"""Corrupt inputs, a new key, stale revisions and a false preflight cannot pass."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import matrix
from matrix import binding, preflight


class InputProof(unittest.TestCase):
    def test_source_executable_driver_and_independent_key_are_pinned(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in ("public.pem", "iris_preflight", "llvm"):
                (root / name).write_bytes(name.encode())
                (root / name).chmod(0o600)
            with (patch.object(binding, "LLVM", root / "llvm"),
                  patch.object(binding, "DISPATCH", (root / "graphics",))):
                (root / "graphics").write_bytes(b"driver")
                (root / "graphics").chmod(0o600)
                payload = binding.expected(root, "a" * 40, "b" * 64, dict.fromkeys(binding.DRIVER, "c" * 64))
                pin = binding.create(root, payload)
                def verify(source="a" * 40, tree="b" * 64):
                    return binding.verify(root, pin, source, tree)
                self.assertEqual(verify(), payload)
                with self.assertRaises(ValueError):
                    binding.verify(root, pin, "a" * 40, "b" * 64, "host")
                with self.assertRaises(FileExistsError):
                    binding.create(root, payload)
                for change in ({"source": "b" * 40}, {"tree": "c" * 64}):
                    with self.assertRaises(ValueError):
                        verify(**change)
                for name in ("public.pem", "iris_preflight", "llvm", "graphics", "iris-proof/public.pem",
                             "iris-proof/inputs.json", "iris-proof/inputs.sig"):
                    path = root / name
                    original = path.read_bytes()
                    path.write_bytes(original + b"x")
                    with self.subTest(name=name), self.assertRaises(ValueError):
                        verify()
                    path.write_bytes(original)
                self.assertEqual(verify(), payload)

    @patch.object(preflight.subprocess, "run")
    def test_success_requires_the_exact_single_thread_postcondition(self, run):
        for code, out, ok in [(17, b"iris renderD128 extra-threads\n", False),
                              (0, b"iris renderD128 extra-threads\n", False),
                              (0, b"software renderD128 single-thread\n", False),
                              (1, b"iris renderD128 single-thread\n", False),
                              (0, b"iris renderD128 single-thread\n", True)]:
            run.return_value = subprocess.CompletedProcess([], code, stdout=out)
            result = preflight.probe(Path("/check"), None, [], {})
            self.assertIs(result["singleThread"], ok)
            self.assertNotIn("/opt/iris", run.call_args.args[0])
            self.assertFalse(result["cefStarted"])
