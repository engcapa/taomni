"""Compare the reviewed x64 release client with the same SDK on the runner."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import tempfile

from build import PLUGIN, compile_client, download, extract
from portable import inventory
from windows import require

# Pin the installed v0.6.15 x64 package used by the six-target release.
# Never derive its trust root from candidate output.
BASELINE = "d5c1c8f09c01b3df7beabc1da477948b039e07a7"
REFERENCE_INDEX = "6c343ba765cffa9d2c50b443d56f0016650f6f3e66788e5795072203c053f1e1"


def inspect(runtime):
    data = inventory(runtime)
    files = json.loads(data)["files"]
    listing = "".join(f"{entry['sha256']}  runtime/{name}\n" for name, entry in sorted(files.items()))
    print(json.dumps({"client": files["taomni_browser.dll"], "count": len(files),
                      "index": sha256(data).hexdigest(), "runtime": sha256(listing.encode()).hexdigest()}),
          flush=True)
    return data


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp).resolve()
    sdk, runtime = root / "sdk", root / "runtime"
    download(root)
    extract(root, sdk, runtime)
    reference = root / "reference"
    subprocess.run(["git", "worktree", "add", "--detach", "--quiet", reference, BASELINE], check=True)
    try:
        for label, path in [("reference", reference / "src-tauri/plugins/tao-browser/native"),
                            ("candidate", PLUGIN / "native"), ("repeat", PLUGIN / "native")]:
            compile_client(path, sdk, runtime, root / label / "obj")
            print(f"Inventory for {label}", flush=True)
            data = inspect(runtime)
            files = json.loads(data)["files"]
            files.pop("taomni_browser.dll")
            if label == "reference":
                reference_files = files
                reference_hash = sha256(data).hexdigest()
            else:
                require(len(files) == 235 and files == reference_files, "Vendor SDK changed")
                if label == "candidate":
                    candidate = data
                elif data != candidate:
                    raise RuntimeError("Client build was not reproducible")
        # Emit both candidate receipts even if the hosted toolchain has
        # drifted. A comparison failure must never rotate the release pin.
        require(reference_hash == REFERENCE_INDEX, "Could not reproduce the released x64 inventory")
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", reference], check=True)
