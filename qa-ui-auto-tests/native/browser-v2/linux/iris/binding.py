"""One-use QA signature binding the CEF tree, isolated driver, preflight and Git revision."""
from __future__ import annotations

import hashlib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import tempfile

from sandbox_observer import require


LLVM = Path("/usr/lib/llvm-18/lib/libLLVM.so.1")
DISPATCH = tuple(Path("/usr/lib/x86_64-linux-gnu") / name for name in
                 ("libGL.so.1.7.0", "libEGL.so.1.1.0", "libGLX.so.0.0.0",
                  "libGLdispatch.so.0.0.0", "libgbm.so.1.0.0", "libdrm.so.2.125.0"))
HASH = re.compile(r"[0-9a-f]{64}")
DRIVER = {"libgallium-25.2.8.so", "libEGL_mesa.so.0.0.0", "libgbm.so.1", "mesa.json"}


def digest(path):
    meta = path.lstat()
    require(stat.S_ISREG(meta.st_mode) and not meta.st_mode & 0o022 and 0 < meta.st_size < 512 * 1024**2,
            "untrusted input")
    with path.open("rb") as stream:
        result = hashlib.file_digest(stream, "sha256").hexdigest()
        require(os.path.samestat(os.fstat(stream.fileno()), meta) and os.path.samestat(meta, path.lstat()),
                "changed input")
        return result


def expected(root, source, tree, driver, topology="direct"):
    require(topology in ("direct", "host") and set(driver) == DRIVER and all(HASH.fullmatch(value) for value in driver.values())
            and re.fullmatch("[0-9a-f]{40}", source) and HASH.fullmatch(tree), "incomplete input binding")
    return dict(scope="linux-iris-blank-v6", topology=topology, source=source, treeSha256=tree, driver=driver,
                signer=digest(root / "public.pem"), preflight=digest(root / "iris_preflight"),
                llvm=digest(LLVM), dispatch={p.name: digest(p) for p in DISPATCH})


def openssl(*args, data=None):
    subprocess.run(["/usr/bin/openssl", *args], input=data, check=True, timeout=30, stdout=subprocess.DEVNULL)


def create(root, inputs):
    """Never replace a prior binding. Keep the private key outside every mounted input."""
    out = root / "iris-proof"
    out.mkdir(mode=0o700)
    data = json.dumps(inputs, sort_keys=True, separators=(",", ":")).encode()
    (out / "inputs.json").write_bytes(data)
    with tempfile.TemporaryDirectory(prefix="cef158-qa-key-") as temp:
        key = Path(temp) / "key.pem"
        openssl("genrsa", "-out", key, "3072")
        openssl("pkey", "-in", key, "-pubout", "-out", out / "public.pem")
        openssl("dgst", "-sha256", "-sign", key, "-out", out / "inputs.sig", data=data)
    for name in ("public.pem", "inputs.sig", "inputs.json"):
        (out / name).chmod(0o600)
    return pin(out)


def pin(out):
    return hashlib.sha256("".join(digest(out / name) for name in
                                  ("public.pem", "inputs.sig", "inputs.json")).encode("ascii")).hexdigest()


def verify(root, expected_pin, source, tree, topology="direct"):
    """A caller-recorded pin also identifies the QA public key. No release trust is implied."""
    out = root / "iris-proof"
    require(HASH.fullmatch(expected_pin) and pin(out) == expected_pin, "unrecognized QA binding")
    data = (out / "inputs.json").read_bytes()
    openssl("dgst", "-sha256", "-verify", out / "public.pem", "-signature", out / "inputs.sig", data=data)
    record = json.loads(data)
    require(record == expected(root, source, tree, record["driver"], topology)
            and digest(root / "public.pem") != digest(out / "public.pem") and pin(out) == expected_pin,
            "mismatched QA input set")
    return record
