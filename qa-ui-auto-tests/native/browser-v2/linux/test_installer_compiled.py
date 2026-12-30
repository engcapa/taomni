"""The local source receipt must cover rustc's actual lib-test inputs."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest

import installer_inputs as inputs


class DirectInputs(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        base = Path(temp.name).resolve()
        self.repo = base / "QA checkout"
        self.binary = base / "debug/deps/taomni_lib-b21ce9f5555487ab"
        self.binary.parent.mkdir(parents=True)
        self.depfile = self.binary.with_suffix(".d")
        self.generated = base / "debug/build/taomni-0123456789abcdef/out"
        self.generated.mkdir(parents=True)
        self.local = ["src-tauri/src/lib.rs", "src-tauri/src/plugin/verify/cef_linux_qa.rs",
                      "src-tauri/src/plugin/verify/cef_linux_qa/admission.rs",
                      "src-tauri/src/plugin/verify/cef_linux_qa/faults.rs",
                      "src-tauri/src/plugin/verify/cef_linux_qa/replacement.rs",
                      "src-tauri/src/plugin/install.rs", "src-tauri/src/plugin/verify.rs",
                      "src-tauri/src/plugin/installation.rs", "test file.json"]
        self.files = {p: "a" * 64 for p in self.local}
        self.paths = [str(Path(p).relative_to("src-tauri")) for p in self.local[:-1]]
        self.paths.append(str(self.repo / "src-tauri/../test file.json"))
        for name in ("mobile_assets.rs", "hbase.pb.rs", "b" * 64):
            (self.generated / name).write_bytes(b"built")
            self.paths.append(str(self.generated / name))

    def record(self, *extra, target=None):
        deps = " ".join(p.replace(" ", "\\ ") for p in self.paths + list(extra))
        self.depfile.write_text(f"{self.depfile}: {deps}\n\n{target or self.binary}: {deps}\n\n")
        return inputs.compiled(self.repo, self.binary, self.files)

    def test_actual_inputs_and_generated_files(self):
        data = self.record("src/lib.rs")
        self.assertEqual(data["local"], sorted(self.local))
        self.assertEqual(len(data["generated"]), 3)
        self.assertNotIn(str(self.repo), str(data))
        self.assertNotIn(str(self.binary.parent), str(data))
        inputs.check_compiled(data, self.files)

    def test_another_checkout_or_an_uncovered_embed_never_passes(self):
        for name in ("src/new.rs", "../other/file.js", str(self.repo.parent / "old/fixture.png"),
                     str(self.generated / "../other.rs")):
            with self.subTest(name=name), self.assertRaises(ValueError):
                self.record(name)
        with self.assertRaises(ValueError):
            self.record(target=self.binary.parent / "stale")

    def test_generated_symlink_or_missing_authority(self):
        data = self.record()
        for local in (data["local"] * 2, [], data["local"][1:], data["local"] + ["unseen.rs"]):
            with self.assertRaises(ValueError):
                inputs.check_compiled(dict(data, local=local), self.files)
        for generated in ({"mobile_assets.rs": "a" * 64}, {"../unknown": "f" * 64}, {}):
            with self.assertRaises(ValueError):
                inputs.check_compiled(dict(data, generated=generated), self.files)
        path = self.generated / "mobile_assets.rs"
        path.unlink()
        path.symlink_to(self.generated / "hbase.pb.rs")
        with self.assertRaises(ValueError):
            self.record()
