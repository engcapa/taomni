"""Exercise native session pipe framing with a standalone transport harness."""
from pathlib import Path
import struct
import subprocess
import sys
import time
import unittest


class TransportTest(unittest.TestCase):
    @unittest.skipUnless(sys.platform == "win32", "Requires a Windows duplex named pipe")
    def test_duplex_reads_progress_during_a_blocked_frame(self):
        for mode in ("duplex", "duplex-cancel", "duplex-close", "duplex-timeout"):
            with self.subTest(mode=mode):
                subprocess.run([binary, mode], check=True, timeout=15 if mode == "duplex-timeout" else 8)

    def test_fragmented_and_maximum_size_inputs(self):
        for size in [5, 8193, 65540]:
            data = b"A" * size
            payload = struct.pack("<I", size) + data
            with subprocess.Popen([binary], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
                child.stdin.write(payload[:2])
                child.stdin.flush()
                time.sleep(.04)
                response, _ = child.communicate(payload[2:], timeout=8)
                self.assertEqual(child.returncode, 0)
                self.assertEqual(response, struct.pack("<II", size + 4, 17) + data)

    def test_invalid_lengths_eof_and_truncation(self):
        for data in (b"", b"123", struct.pack("<I", 4), struct.pack("<I", 65541),
                     struct.pack("<I", 9) + b"ab"):
            result = subprocess.run([binary], input=data, capture_output=True, timeout=8)
            self.assertEqual(result.returncode, 4)
            self.assertEqual(result.stdout, b"")

    def test_backpressure_and_unread_pipe_shutdown(self):
        with subprocess.Popen([binary, "saturate"], stdin=subprocess.PIPE, stdout=subprocess.PIPE) as child:
            try:
                self.assertEqual(child.wait(timeout=5), 0)
            finally:
                if child.poll() is None:
                    child.kill()
                    child.wait(timeout=5)


if __name__ == "__main__":
    binary = str(Path(sys.argv.pop(1)).resolve(strict=True))
    unittest.main()
