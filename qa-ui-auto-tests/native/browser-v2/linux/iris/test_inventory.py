"""Regression controls for executable image coverage and complete raw batches."""
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

from review import matrix, role_proof


class Inventory(unittest.TestCase):
    def test_only_the_bound_driver_may_extend_the_system_inventory(self):
        libraries = ["ld-linux-x86-64.so.2", "libEGL.so.1.1.0", "libc.so.6"]
        files = {name: dict(major=10, minor=20, inode=index, bytes=200, sha256="a" * 64)
                 for index, name in enumerate(libraries, 1)}
        browser = dict(pid=3, systemImages=libraries, otherExecutableFiles=0)
        gpu = dict(pid=4, systemImages=libraries, otherExecutableFiles=3,
                   rejectedImageClasses={"other-system": 1, "outside-system": 2})
        sample = dict(roles=[browser, gpu, dict(gpu, pid=5)], systemFiles=files,
                      verifiedRoles=[[3, 1, "browser"], [4, 2, "gpu-process"], [5, 3, "gpu-process-broker"]],
                      driverImages=dict.fromkeys(["libLLVM.so.1", "libgallium-25.2.8.so", "libEGL_mesa.so.0.0.0"],
                                                "b" * 64))
        dispatch = {"libEGL.so.1.1.0": "a" * 64}
        original = deepcopy(sample)
        role_proof.mappings(sample, dispatch)
        self.assertEqual(sample, original)
        with self.assertRaises(ValueError):
            role_proof.mapped_system.check_sample(sample, {})
        for index, change in [(0, dict(otherExecutableFiles=1)), (1, dict(otherExecutableFiles=2)),
                              (2, dict(rejectedImageClasses={"outside-system": 3})),
                              (0, dict(systemImages=libraries[::2])), (0, dict(systemImages=libraries[1:]))]:
            data = deepcopy(original)
            data["roles"][index].update(change)
            with self.subTest(role=index, change=change), self.assertRaises(ValueError):
                role_proof.mappings(data, dispatch)
        with self.assertRaises(ValueError):
            role_proof.mappings(sample, {"libEGL.so.1.1.0": "b" * 64})

    def test_batch_covers_every_json_and_log_and_forbids_extras(self):
        with TemporaryDirectory() as temp:
            directory = Path(temp)
            paths = [directory / "preflight.json"]
            for mode in matrix.MODES:
                for index in (1, 2, 3):
                    paths.extend(directory / f"{mode}-{index}.{suffix}" for suffix in ("json", "log"))
            for path in paths:
                path.write_bytes(b"fixture")
                path.chmod(0o600)
            pin = matrix.transcript(directory)
            for path in paths:
                path.write_bytes(b"changed")
                self.assertNotEqual(matrix.transcript(directory), pin)
                path.write_bytes(b"fixture")
            self.assertEqual(matrix.transcript(directory), pin)
            extra = directory / "x11-4.json"
            extra.write_bytes(b"extra")
            with self.assertRaises(ValueError):
                matrix.transcript(directory)
            extra.unlink()
            paths[0].unlink()
            with self.assertRaises(ValueError):
                matrix.transcript(directory)
