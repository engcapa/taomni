"""Exercise the Linux candidate source closure and optional toolchain without executing it."""
from pathlib import Path
import re
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import build_candidate as candidate
import qa_compiler


class CandidateInputs(unittest.TestCase):
    def test_all_local_headers_are_recorded_even_behind_conditional_includes(self):
        pending = ["host.cc", "client.cc"]
        visited = set()
        while pending:
            name = pending.pop()
            if name in visited:
                continue
            self.assertIn(name, candidate.SOURCES)
            visited.add(name)
            source = (candidate.HERE / name).read_text()
            for header in re.findall(r'^\s*#\s*include\s*"([^"]+)"', source, re.M):
                if not header.startswith("include/"):
                    pending.append(header)
        self.assertTrue({"supervised_child.h", "service_proc.h"} <= visited)
        self.assertIn("qa_compiler.py", candidate.SOURCES)

    def test_bundle_cannot_replace_system_default_silently(self):
        self.assertEqual(qa_compiler.compiler(None), "/usr/bin/g++-14")
        with self.assertRaises(ValueError):
            qa_compiler.compiler(".")

    def test_all_tool_inputs_are_bound_before_selection(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            compiler = root / qa_compiler.DRIVER
            compiler.parent.mkdir(parents=True)
            compiler.write_bytes(b"fake")
            header = root / "header"
            header.write_bytes(b"h")
            for path in (compiler.parent.parent, compiler.parent):
                path.chmod(0o700)
            for path in (compiler, header):
                path.chmod(0o600)
            link = root / "link"
            link.symlink_to("header")
            with self.assertRaises(ValueError):
                qa_compiler.compiler(temp)
            with patch.object(qa_compiler, "PIN", qa_compiler.inventory(root)):
                self.assertEqual(qa_compiler.compiler(temp), str(compiler))
                header.write_bytes(b"H")
                with self.assertRaises(ValueError):
                    qa_compiler.compiler(temp)
                header.write_bytes(b"h")
                link.unlink()
                link.symlink_to("elsewhere")
                with self.assertRaises(ValueError):
                    qa_compiler.compiler(temp)
                link.unlink()
                link.symlink_to("header")
                root.chmod(0o755)
                with self.assertRaises(ValueError):
                    qa_compiler.compiler(temp)
