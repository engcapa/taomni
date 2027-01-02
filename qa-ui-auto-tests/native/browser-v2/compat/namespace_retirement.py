"""Test the local protected Linux comparison before launching its CEF client."""
from pathlib import Path
import subprocess
import tempfile

from runtime import MODULE, require


def verify(include: Path):
    source = Path(__file__).with_name("namespace_retirement_test.cc")
    with tempfile.TemporaryDirectory(dir=include.parent) as directory:
        target = Path(directory) / "test-retirement"
        subprocess.run(["clang++", "-std=c++20", "-Wall", "-Werror", "-O2",
                        "-DTAO_LINUX_NAMESPACE_SDK", "-DTAO_QA_REAP_EVIDENCE",
                        "-I", MODULE / "native", "-I", include, source, "-o", target],
                       check=True, timeout=90)
        checks = [
            ("filter", 0, b""), ("network", 0, b""), ("natural", 0, b""),
            ("late-one", 105, b"tao-reap:one\n"),
            ("nonzero", 105, b"tao-reap:nonzero\n"), ("late", 105, b"tao-reap:nonzero\n"),
            ("kill", 105, b"tao-reap:sigkill\n"), ("signal", 105, b"tao-reap:sigterm\n"),
            ("timeout", 105, b"tao-reap:sigkill\n"), ("parent", 106, b""),
        ]
        for trial, status, marker in checks:
            result = subprocess.run(["unshare", "--map-current-user", "--pid", "--mount-proc",
                                     "--fork", "--keep-caps", target, trial],
                                    capture_output=True, timeout=5)
            require(result.returncode == status and result.stderr == marker and not result.stdout,
                    f"Namespace guard retirement check failed for {trial} ({result.returncode})")
