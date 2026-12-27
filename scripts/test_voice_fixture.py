"""Hosted voice fixture transport contracts without downloading external media."""
import hashlib
import importlib.util
import io
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError


SPEC = importlib.util.spec_from_file_location(
    "voice_fixture", Path(__file__).with_name("voice-fixture.py")
)
voice_fixture = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(voice_fixture)


class VoiceFixtureDownloadTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.target = Path(self.temp.name) / "fixture.wav"
        self.part = self.target.with_suffix(".wav.part")
        self.url = "https://example.test/fixture.wav"
        self.content = b"pinned fixture bytes"
        self.sha = hashlib.sha256(self.content).hexdigest()

    def http_error(self, status):
        return HTTPError(self.url, status, "test HTTP error", {}, None)

    def test_transient_503_retries_and_verifies_exact_bytes(self):
        with patch.object(voice_fixture.urllib.request, "urlopen", side_effect=[
            self.http_error(503), io.BytesIO(self.content)
        ]) as fetch, patch.object(voice_fixture.time, "sleep") as sleep:
            voice_fixture.download(self.url, self.target, self.sha)
        self.assertEqual(fetch.call_count, 2)
        sleep.assert_called_once_with(3)
        self.assertEqual(self.target.read_bytes(), self.content)
        self.assertFalse(self.part.exists())

    def test_permanent_error_and_checksum_mismatch_fail_closed(self):
        for response, error in ((self.http_error(404), HTTPError),
                                (io.BytesIO(b"wrong"), ValueError)):
            with self.subTest(error=error), patch.object(
                voice_fixture.urllib.request, "urlopen", side_effect=[response]
            ) as fetch, patch.object(voice_fixture.time, "sleep") as sleep:
                with self.assertRaises(error):
                    voice_fixture.download(self.url, self.target, self.sha)
                fetch.assert_called_once()
                sleep.assert_not_called()
                self.assertFalse(self.target.exists())
                self.assertFalse(self.part.exists())

    def test_retry_exhaustion_preserves_existing_target(self):
        self.target.write_bytes(b"old incorrect bytes")
        with patch.object(voice_fixture.urllib.request, "urlopen", side_effect=[
            self.http_error(503), self.http_error(503)
        ]) as fetch, patch.object(voice_fixture.time, "sleep") as sleep:
            with self.assertRaises(HTTPError):
                voice_fixture.download(self.url, self.target, self.sha, attempts=2)
        self.assertEqual(fetch.call_count, 2)
        sleep.assert_called_once_with(3)
        self.assertEqual(self.target.read_bytes(), b"old incorrect bytes")
        self.assertFalse(self.part.exists())


if __name__ == "__main__":
    unittest.main()
