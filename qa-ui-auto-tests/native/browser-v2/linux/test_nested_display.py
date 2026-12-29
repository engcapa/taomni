"""An isolated display control must never gain a second display route."""
from pathlib import Path
import os
import tempfile
import unittest
from unittest.mock import patch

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

    def test_never_pass_mixed_ambient_or_foreign_display_channels_to_cef(self):
        x11 = {"DISPLAY": ":95", "XAUTHORITY": "/etc/qa-xauth"}
        wayland = {"WAYLAND_DISPLAY": "/run/bv2-wayland"}
        extras = {"HOME": "/private", "DBUS_SESSION_BUS_ADDRESS": "foreign", "PATH": "/bin"}
        self.assertEqual(display_environment({**x11, **extras}), x11)
        self.assertEqual(display_environment({**wayland, **extras}), {
            **wayland, "XDG_SESSION_TYPE": "wayland", "GDK_BACKEND": "wayland",
        })
        for item in ({}, extras, {**x11, **wayland}, {"DISPLAY": ":95"},
                     {"WAYLAND_DISPLAY": "wayland-system"}, {**wayland, "XAUTHORITY": "/other"},
                     {**x11, "XAUTHORITY": "/system"}, {**x11, "DISPLAY": "host:0"}):
            with self.subTest(item=item), self.assertRaises(ValueError):
                display_environment(item)
