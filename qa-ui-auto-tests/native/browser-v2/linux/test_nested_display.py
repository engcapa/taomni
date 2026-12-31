"""An isolated display control must never gain a second display route."""
from pathlib import Path
import os
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import build_candidate as candidate
from control import display_environment
from nested_display import bindings, check_peer, server_command


class DisplayBoundaries(unittest.TestCase):
    def test_only_selected_socket_and_no_server_runtime_mounts(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            wayland = bindings(root, "wayland")
            xwayland = bindings(root, "xwayland")
            self.assertEqual(wayland.count("--ro-bind"), 1)
            self.assertEqual(xwayland.count("--ro-bind"), 2)
            self.assertNotIn("DISPLAY", wayland)
            self.assertNotIn("XAUTHORITY", wayland)
            self.assertNotIn("WAYLAND_DISPLAY", xwayland)
            for control in (wayland, xwayland):
                self.assertNotIn("--bind", control)
                self.assertNotIn(str(root / "x11/X94"), control)
                self.assertNotIn(str(root / "runtime/outer"), control)
                self.assertNotIn("/usr", control)
                self.assertNotIn("/workspace", control)
            with self.assertRaises(ValueError):
                bindings(root, "other")
            with patch.dict(os.environ, {}, clear=True):
                with patch("os.getuid", return_value=1000, create=True):
                    command = server_command(root, "xwayland")
                self.assertIn("--unshare-all", command)
                self.assertIn("--clearenv", command)
                self.assertNotIn("--share-net", command)
                self.assertNotIn("/workspace", command)
            regular = root / "regular"
            regular.write_bytes(b"not a socket")
            with self.assertRaisesRegex(ValueError, "untrusted display socket"):
                check_peer(regular, 3, 2)

    def test_extracted_weston_only_reaches_the_compositor(self):
        with tempfile.TemporaryDirectory() as directory, patch("os.getuid", return_value=1000, create=True):
            root = Path(directory).resolve()
            prefix = root / "west"
            (prefix / "bin").mkdir(parents=True)
            with patch.dict(os.environ, {"BV2_QA_WESTON_USR": str(prefix)}, clear=True):
                with self.assertRaisesRegex(ValueError, "missing isolated Weston"):
                    server_command(root, "wayland")
                (prefix / "bin/weston").touch()
                for mode in ("xwayland", "wayland"):
                    command = server_command(root, mode)
                    pos = command.index(str(prefix))
                    self.assertEqual(command[pos - 1:pos + 2], ["--ro-bind", str(prefix), "/opt/west"])
                    self.assertNotIn("--overlay-src", command)
                    self.assertNotIn(str(prefix), bindings(root, mode))
                with self.assertRaises(ValueError):
                    server_command(root, "x11")
                os.environ["BV2_QA_USR"] = str(root)
                with self.assertRaisesRegex(ValueError, "ambiguous display runtime"):
                    server_command(root, "wayland")

    def test_never_pass_mixed_ambient_or_foreign_display_channels_to_cef(self):
        x11 = {"DISPLAY": ":95", "XAUTHORITY": "/etc/qa-xauth"}
        wayland = {"WAYLAND_DISPLAY": "/run/bv2-wayland"}
        extras = {"HOME": "/private", "DBUS_SESSION_BUS_ADDRESS": "foreign", "PATH": "/bin"}
        self.assertEqual(display_environment({**x11, **extras}), x11)
        self.assertEqual(display_environment({**wayland, **extras}), {
            **wayland, "XDG_SESSION_TYPE": "wayland", "GDK_BACKEND": "wayland",
        })
        for item in ({}, extras, {**x11, **wayland}, {"DISPLAY": ":95"},
                     {**x11, "WAYLAND_SOCKET": "5"}, {**wayland, "WAYLAND_SOCKET": "5"},
                     {"WAYLAND_DISPLAY": "wayland-system"}, {**wayland, "XAUTHORITY": "/other"},
                     {**x11, "XAUTHORITY": "/system"}, {**x11, "DISPLAY": "host:0"}):
            with self.subTest(item=item), self.assertRaises(ValueError):
                display_environment(item)

    def test_display_selection_and_window_lifetime_in_the_qa_client(self):
        for header in ("wayland_policy.h", "wayland_window.h", "cef_handlers.h"):
            self.assertIn(header, candidate.SOURCES)
        with tempfile.TemporaryDirectory() as work:
            binary = str(Path(work) / "wayland-policy-test")
            subprocess.run([candidate.CXX, *candidate.FLAGS, "test_wayland_policy.cc", "-o", binary],
                           cwd=candidate.HERE, check=True, timeout=90, env=candidate.ENV)
            subprocess.run([binary], cwd=work, check=True, timeout=10, env=candidate.ENV)
