"""Assemble a driverless, private X11 desktop for local Linux observations."""

import subprocess


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def directory(path):
    return path.is_absolute() and path.resolve() == path and path.is_dir()


def layer(path, overlay):
    if not overlay:
        return ["--ro-bind", path, path]
    # This is a trusted local desktop sysroot supplied by the operator,
    # never from a test case, an imported document or a run receipt.
    require(overlay.is_absolute() and overlay.resolve() == overlay and overlay.is_dir()
            and len(overlay.parts) > 2, "Invalid desktop sysroot")
    if path == "/usr":
        require(overlay.name == "usr" and (overlay / "lib").is_dir(), "Expected a /usr tree")
    else:
        config = overlay / "taomni-qa-fonts.conf"
        require(config.is_file() and config.resolve() == config, "Expected QA font config")
    return ["--overlay-src", path, "--overlay-src", str(overlay), "--ro-overlay", path]


def sandbox(binary, stage, out, *, usr=None, fonts=None, with_rdp=False):
    require(binary.name == "taomni" and binary.is_file(), "Unexpected Linux application")
    require(directory(out) and directory(stage) and not any(out.iterdir()), "Expected empty output")
    require(not out.is_relative_to(stage) and not stage.is_relative_to(out), "Shared report path")
    require(not binary.is_relative_to(out), "Writable application image")
    command = [
        "/usr/bin/bwrap", "--clearenv", "--unshare-all", "--die-with-parent",
        "--new-session", "--hostname", "bv2-dialog", "--cap-drop", "ALL",
        *layer("/usr", usr),
        "--symlink", "usr/bin", "/bin", "--symlink", "usr/lib", "/lib",
        "--symlink", "usr/lib64", "/lib64", "--symlink", "usr/sbin", "/sbin",
        "--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp", "--tmpfs", "/run",
        "--tmpfs", "/home", "--dir", "/home/qa", "--perms", "0700", "--dir", "/run/qa",
        *layer("/etc/fonts", fonts),
    ]
    for name in ("ld.so.cache", "passwd", "group", "ssl/certs", "xdg", "alternatives"):
        command += ["--ro-bind", "/etc/" + name, "/etc/" + name]
    payload = ["taomni", "resources"]
    if with_rdp:
        payload.append("rdp-probe")
    for name in payload:
        path = binary.parent / name
        require(path.resolve() == path and (path.is_dir() if name == "resources" else path.is_file()),
                "Missing or redirected application payload")
        command += ["--ro-bind", str(path), "/opt/qa/" + name]
    command += [
        "--ro-bind", str(stage), "/opt/case", "--bind", str(out), "/output",
        "--setenv", "HOME", "/home/qa", "--setenv", "PATH", "/usr/bin:/bin",
        "--setenv", "LANG", "C.UTF-8", "--setenv", "XDG_RUNTIME_DIR", "/run/qa",
        "--setenv", "XDG_CURRENT_DESKTOP", "XFCE", "--setenv", "XDG_SESSION_TYPE", "x11",
        "--setenv", "GDK_BACKEND", "x11", "--setenv", "GTK_MODULES", "atk-bridge",
        "--setenv", "NO_AT_BRIDGE", "0", "--chdir", "/home/qa",
    ]
    if fonts:
        command += ["--setenv", "FONTCONFIG_FILE", "/etc/fonts/taomni-qa-fonts.conf"]
    command += [
        "dbus-run-session", "--", "xvfb-run", "-a", "-s", "-screen 0 1440x900x24 -nolisten tcp",
        "bash", "/opt/case/observe.sh",
    ]
    return command


def launch(args, binary, stage, out, *inputs, with_rdp=False):
    command = sandbox(binary, stage, out, usr=args.usr_overlay, fonts=args.fonts_overlay,
                      with_rdp=with_rdp)
    subprocess.run([*command, *inputs], check=True, timeout=420,
                   env={"PATH": "/usr/bin:/bin", "LANG": "C.UTF-8"})
