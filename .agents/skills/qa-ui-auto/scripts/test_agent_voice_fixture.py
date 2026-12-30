"""Local conversion contracts with synthetic PCM, no model or hosted I/O."""
import hashlib
import os
from pathlib import Path
import runpy
import struct
import tempfile
import unittest
from unittest.mock import patch
import wave

from qa_ui_auto.fixtures import module_voice


ROOT = Path(__file__).resolve().parents[4]


class OwnerVoiceFixtureTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="owner-voice-unit-")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.output = self.root / "taomni/agent-voice-fixture/brief.wav"
        self.pcm = self.root / "frames"
        self.source = self.root / "jfk.wav"
        self.tool = runpy.run_path(str(ROOT / "scripts/voice-fixture.py"))
        self.synthesize(4000)

    def synthesize(self, frames):
        values = [-32768, 0, 16384, 32767] * ((frames + 3) // 4)
        self.frames = struct.pack(f"<{frames}h", *values[:frames])
        with wave.open(str(self.source), "wb") as wav:
            wav.setparams((1, 2, 16000, 0, "NONE", "not compressed"))
            wav.writeframes(self.frames)
        self.tool["WAV_SHA"] = self.tool["digest"](self.source)
        self.pcm.write_bytes(self.tool["pcm_f32"](self.source))

    def stage(self):
        with patch.object(module_voice.runpy, "run_path", return_value=self.tool):
            return module_voice.stage_owner_fixture(ROOT, self.root, self.root, self.pcm)

    def test_exact_samples_single_canonical_header_and_sha(self):
        digest = self.stage()
        self.assertEqual(digest, hashlib.sha256(self.output.read_bytes()).hexdigest())
        self.assertEqual(self.output.stat().st_size, 44 + len(self.frames))
        if os.name == "posix":
            self.assertEqual(self.output.stat().st_mode & 0o077, 0)
        with wave.open(str(self.output), "rb") as wav:
            self.assertEqual((wav.getnchannels(), wav.getsampwidth(), wav.getframerate()), (1, 2, 16000))
            self.assertEqual(wav.readframes(4000), self.frames)
        with self.assertRaises(FileExistsError):
            self.stage()
        self.assertEqual(digest, self.tool["digest"](self.output))

    def test_either_input_changed_prevents_creation(self):
        self.pcm.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "do not match"):
            self.stage()
        self.assertFalse(self.output.exists())
        self.source.write_bytes(b"changed")
        with self.assertRaisesRegex(RuntimeError, "source sample changed"):
            self.stage()
        self.assertFalse(self.output.exists())

    def test_duration_bounds_and_invalid_floats(self):
        for count in (3999, 480001):
            self.synthesize(count)
            with self.assertRaisesRegex(RuntimeError, "do not match"):
                self.stage()
            self.assertFalse(self.output.exists())
        for sample in (float("nan"), float("inf"), -1.1, 1.1):
            values = struct.pack("<f", sample) * 4000
            self.tool["pcm_f32"] = lambda source: values
            self.pcm.write_bytes(values)
            with self.assertRaisesRegex(RuntimeError, "Invalid speech sample"):
                self.stage()
            self.assertFalse(self.output.exists())


if __name__ == "__main__":
    unittest.main()
