"""Exercise the entry checks with inert binaries and real per-mount flags."""

from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from build_candidate import CXX, ENV, FLAGS, HERE
from distribution import require
from runtime_image import CLIENT, HOST


ROOT = Path("/opt/taomni-cef-qa")


def run() -> dict:
    with TemporaryDirectory(prefix="taomni-qa-entry-") as work:
        image = Path(work)
        client, supervisor, library = image / CLIENT, image / HOST, image / "libcef.so"
        subprocess.run([CXX, *FLAGS, "test_installed.cc", "-o", str(client)],
                       cwd=HERE, check=True, timeout=90, env=ENV)
        shutil.copyfile(client, supervisor)
        client.chmod(0o500)
        supervisor.chmod(0o500)
        library.write_bytes(b"inert metadata control")
        library.chmod(0o400)
        graphics = [image / name for name in ("libvulkan.so.1", "libvk_swiftshader.so", "vk_swiftshader_icd.json")]
        for path in graphics:
            shutil.copy(library, path)
        denied = []

        def observe(target, *, writable=False, marker=None, mutable_marker=False, overlay=None,
                    host_marker=None, mutable_host=False):
            command = [
                "/usr/bin/bwrap", "--unshare-all", "--die-with-parent", "--new-session", "--clearenv",
                "--ro-bind", "/usr", "/usr", "--symlink", "usr/lib", "/lib", "--symlink", "usr/lib64", "/lib64",
                "--proc", "/proc", "--dev", "/dev", "--dir", "/opt",
                "--bind" if writable else "--ro-bind", str(image), str(ROOT), str(ROOT / target.name),
            ]
            if overlay is not None:
                # Same inode, flags, device and mode, different bind mount.
                command[-1:-1] = ["--ro-bind", str(overlay), str(ROOT / overlay.name)]
            if marker is not None:
                command[-1:-1] = ["--bind" if mutable_marker else "--ro-bind", str(marker),
                                  "/opt/taomni-display-blank"]
            if host_marker is not None:
                command[-1:-1] = ["--bind" if mutable_host else "--ro-bind", str(host_marker),
                                  "/opt/taomni-host-display-blank"]
            return subprocess.check_output(command, env=ENV, timeout=10)

        def reject(reason, target=client, **options):
            require(observe(target, **options) == b"denied\n", "unexpected entry accepted: " + reason)
            denied.append(reason)

        def valid():
            require(observe(client) == b"client\n" and observe(supervisor) == b"supervisor\n",
                    "wrong running image or mount")

        valid()
        manifest = graphics[-1]
        require(observe(client, marker=manifest) == b"display\n", "display scope missing")
        reject("wrong-display-inode", marker=library)
        reject("mutable-display-mount", marker=manifest, mutable_marker=True)
        reject("host-display-scope", supervisor, marker=manifest)
        for entry in (client, supervisor):
            require(observe(entry, host_marker=manifest) == b"hosted\n", "no hosted display scope")
            reject("mixed-markers-" + entry.name, entry, marker=manifest, host_marker=manifest)
            reject("mutable-host-marker-" + entry.name, entry, host_marker=manifest, mutable_host=True)
            reject("wrong-host-marker-" + entry.name, entry, host_marker=library)
        for path in (client, supervisor, library, *graphics):
            reject("overmount-" + path.name, overlay=path)
            reject("sibling-overmount-" + path.name, supervisor, overlay=path)
        reject("writable", writable=True)
        alias = image / "different"
        shutil.copy(client, alias)
        reject("different-inode", alias)
        alias.unlink()
        image.chmod(0o750)
        reject("directory-mode")
        image.chmod(0o700)
        supervisor.chmod(0o700)
        reject("supervisor-mode")
        supervisor.chmod(0o500)
        client.chmod(0o600)
        reject("client-mode", supervisor)
        client.chmod(0o500)
        library.chmod(0o500)
        reject("library-mode", supervisor)
        library.chmod(0o400)
        alias.hardlink_to(library)
        reject("linked-library")
        library.unlink()
        reject("missing-library", supervisor)
        library.symlink_to(alias.name)
        reject("redirected-library")
        library.unlink()
        alias.rename(library)
        supervisor.rename(alias)
        reject("missing-sibling")
        alias.rename(supervisor)
        for path in graphics:
            path.rename(alias)
            reject("missing-" + path.name)
            reject("sibling-missing-" + path.name, supervisor)
            alias.rename(path)
        valid()
    require(not image.exists(), "entry control cleanup failed")
    return {"denied": denied, "retry": True, "cleaned": True}
