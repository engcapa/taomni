"""Compile the actual DRM control and exercise real nested user namespaces."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))
import linux_drm
from runtime import MODULE


@unittest.skipUnless(sys.platform == "linux", "Linux device metadata")
class RenderNodeTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        self.source = Path(__file__).with_name("render_node_test.cc")
        self.probe = self.folder / "render-node"

    def compile(self, *args, reject=False):
        result = subprocess.run(
            ["c++", "-std=c++20", "-Wall", "-Wextra", "-Werror", "-O2", "-UNDEBUG", *args,
             "-I", MODULE / "native", self.source, "-o", self.probe],
            capture_output=True, text=True, timeout=60)
        if reject:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("DRM ownership snapshots require", result.stderr)
        else:
            self.assertEqual(result.returncode, 0, result.stderr)

    def check(self, *args):
        subprocess.run([self.probe, *args], check=True, timeout=15, cwd=self.folder)

    def test_changed_object_and_untrusted_host_are_denied(self):
        self.compile()
        self.check()

    def test_the_qa_proof_must_identify_the_same_device_and_build(self):
        proof = '-DTAO_QA_DRM_PROOF="6:859:57984:8624:0"'
        self.compile(proof, reject=True)
        self.compile("-DTAO_POSIX_RELEASE", "-DTAO_LINUX_STOCK_COMPARISON", proof, reject=True)
        self.compile("-DTAO_LINUX_STOCK_COMPARISON", proof)
        self.check("--synthetic-proof")
        self.compile("-DTAO_LINUX_STOCK_COMPARISON", proof.replace(':0"', ':97"'))
        self.check()

    @unittest.skipUnless(os.getenv("TAOMNI_QA_DRM_USERNS") == "1",
                         "needs a local render device and unprivileged user namespaces")
    def test_real_nested_namespaces_require_the_exact_local_stock_snapshot(self):
        token = linux_drm.snapshot()
        self.assertTrue(token)
        self.compile()
        self.check("--namespace")
        self.compile("-DTAO_LINUX_STOCK_COMPARISON", f'-DTAO_QA_DRM_PROOF="{token}"')
        self.check("--namespace-proof")
        self.compile("-DTAO_LINUX_STOCK_COMPARISON", f'-DTAO_QA_DRM_PROOF="{token}1"')
        self.check("--namespace")
        self.assertEqual(linux_drm.snapshot(), token)
        subprocess.run(["unshare", "--map-current-user", "--fork", sys.executable, "-B", "-c",
                        "import linux_drm; assert not linux_drm.snapshot()"],
                       cwd=self.source.parent, check=True, timeout=15)

    def configure(self, sdk, output, *args, env=None):
        return subprocess.run(
            ["cmake", "-S", MODULE / "native", "-B", self.folder / output, "-G", "Ninja",
             "-DCMAKE_BUILD_TYPE=Release", "-DTAO_POSIX_CANDIDATE=ON",
             "-DCMAKE_EXPORT_COMPILE_COMMANDS=ON", "-DUSE_SANDBOX=ON", f"-DCEF_ROOT={sdk}", *args],
            capture_output=True, text=True, timeout=60, env=env)

    def test_cmake_rejects_a_proof_outside_the_ordinary_local_stock_package(self):
        sdk = self.folder / "sdk"
        (sdk / "include").mkdir(parents=True)
        (sdk / "include/cef_version.h").touch()
        proof = "-DTAO_LOCAL_DRM=6:859:57984:8624:1"
        stock = "-DTAO_LINUX_STOCK_COMPARISON=ON"
        for i, flags in enumerate(((proof,), ("-DTAO_POSIX_RELEASE=ON", proof),
                                   ("-DTAO_QA_RELAY_ONLY=ON", proof),
                                   (stock, "-DTAO_LOCAL_DRM=OFF"),
                                   (stock, "-DTAO_LOCAL_DRM=1:2:3:4:5;tainted"),
                                   (stock, "-DTAO_QA_MEDIA_SOURCE=ON", proof),
                                   (stock, "-DTAO_QA_DRM_PROOF=1:2:3:4:5"))):
            with self.subTest(flags=flags):
                result = self.configure(sdk, f"deny{i}", *flags)
                self.assertNotEqual(result.returncode, 0)
                self.assertIn("device snapshot is only valid", result.stderr)
        for flag in ("CI", "GITHUB_ACTIONS"):
            result = self.configure(sdk, flag, stock, proof, env={**os.environ, flag: "true"})
            self.assertNotEqual(result.returncode, 0)
            self.assertIn("device snapshot is only valid", result.stderr)

    @unittest.skipUnless(os.getenv("TAOMNI_QA_DRM_CEF_ROOT"), "needs the pinned stock Linux SDK")
    def test_real_cmake_proof_only_reaches_the_qa_engine_entry(self):
        sdk = os.environ["TAOMNI_QA_DRM_CEF_ROOT"]
        token = linux_drm.snapshot()
        self.assertTrue(token)
        for name, flags in (("stock", ["-DTAO_LINUX_STOCK_COMPARISON=ON", f"-DTAO_LOCAL_DRM={token}"]),
                            ("release", ["-DTAO_POSIX_RELEASE=ON"])):
            result = self.configure(sdk, name, "-DCMAKE_CXX_COMPILER=clang++",
                                    "-DCMAKE_C_COMPILER=clang", *flags)
            self.assertEqual(result.returncode, 0, result.stderr)
            work = self.folder / name
            entries = json.loads((work / "compile_commands.json").read_bytes())
            entry, = [item for item in entries if item["file"].endswith("/posix/entry.cc")]
            self.assertEqual("TAO_QA_DRM_PROOF" in entry["command"], name == "stock")
            self.assertEqual(token in entry["command"], name == "stock")
            for item in entries:
                if name == "release" or "taomni_browser.dir/" not in item["command"]:
                    self.assertNotIn("TAO_QA_DRM_PROOF", item["command"])
            subprocess.run(["cmake", "--build", work, "--parallel", "1", "--target",
                            "CMakeFiles/taomni_browser.dir/posix/entry.cc.o"],
                           check=True, timeout=120, cwd=work)
