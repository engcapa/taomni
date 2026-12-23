"""Test only helper communication. No desktop, UI traversal or input is performed."""
from pathlib import Path
import subprocess
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import patch

from qa_ui_auto import browser_x11_target as target
from qa_ui_auto.steps import StepError


class ObserverChannel(unittest.TestCase):
    def test_child_writes_one_reply_even_when_a_native_library_writes_to_fd_one(self):
        helper = Path(target.__file__).with_name("browser_x11_atspi.py")
        command = (
            "import os,runpy,sys; h=runpy.run_path(sys.argv[1]);"
            "h['write_reply'](lambda: (os.write(1,b'native chatter\\n'),"
            "os.write(2,b'another diagnostic\\n'),{'state':'not-exposed'})[-1])"
        )
        done = subprocess.run([sys.executable, "-I", "-c", command, str(helper)],
                              capture_output=True, check=True, timeout=4)
        self.assertEqual(done.stdout, b'{"state":"not-exposed"}\n')
        self.assertIn(b"native chatter", done.stderr)
        self.assertIn(b"another diagnostic", done.stderr)

    def test_child_errors_remain_non_authorizing_and_expose_only_the_failure_class(self):
        bounds = {"x": 0, "y": 0, "width": 100, "height": 100}
        def check(category, **outcome):
            with patch.object(target.subprocess, "run", **outcome) as child:
                with self.assertRaises(StepError) as failure:
                    target.lookup(71, "fixture title", bounds, "qa-fixture-link-browser-site-a")
            self.assertEqual(str(failure.exception), "browser_site_click: owned X11 link observer unavailable (" + category + ")")
            self.assertEqual(child.call_args.kwargs["stderr"], subprocess.DEVNULL)
        check("launch", side_effect=OSError("unrelated pathname"))
        check("timeout", side_effect=subprocess.TimeoutExpired("unrelated command", 7))
        for rc, cat in [(2, "exit:2"), (-11, "signal:11")]:
            check(cat, return_value=SimpleNamespace(returncode=rc, stdout=b'{"state":"no-provider"}'))
        for data, cat in [(b"", "reply-size"), (b"a"*193, "reply-size"), (b"\xff", "reply-format"),
                          (b'{"state":"ambiguous","state":"no-provider"}', "reply-format"),
                          (b'noise\n{"state":"exact","x":5,"y":5}', "reply-format")]:
            check(cat, return_value=SimpleNamespace(returncode=0, stdout=data))

    def test_linux_hosts_install_the_accessibility_service_not_only_the_gi_interface(self):
        setup = (Path(__file__).parent/"ci_linux_setup.sh").read_text()
        packages = setup.split('  if [[ "$profile" == *wayland ]]', 1)[0]
        self.assertIn("gir1.2-atspi-2.0", packages)
        self.assertIn("at-spi2-core", packages)
