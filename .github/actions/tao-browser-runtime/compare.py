"""Compare the reviewed x64 release client with the same SDK on the runner."""
from hashlib import sha256
import json
from pathlib import Path
import subprocess
import tempfile

from build import PLUGIN, compile_client, download, extract
from portable import inventory

BASELINE = "0d67fa60f643aa4a290f4c46dac928cd006324f0"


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
            if label == "candidate":
                candidate = data
            if label == "repeat" and data != candidate:
                raise RuntimeError("Client build was not reproducible")
    finally:
        subprocess.run(["git", "worktree", "remove", "--force", reference], check=True)
