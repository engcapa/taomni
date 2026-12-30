"""Build the session contract without starting either CEF process."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest

import build_candidate as candidate


class Order(unittest.TestCase):
    def test_small_host_and_client_order(self):
        self.assertIn("control_order.h", candidate.SOURCES)
        self.assertIn("role_policy.h", candidate.SOURCES)
        self.assertIn("direct_service.h", candidate.SOURCES)
        self.assertIn("document_policy.h", candidate.SOURCES)
        with TemporaryDirectory() as work:
            binary = str(Path(work) / "order")
            subprocess.run([candidate.CXX, *candidate.FLAGS, "test_control_order.cc", "-o", binary],
                           cwd=candidate.HERE, check=True, timeout=90, env=candidate.ENV)
            subprocess.run([binary], cwd=work, check=True, timeout=10, env=candidate.ENV)
