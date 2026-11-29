from pathlib import Path
import unittest

from qa_ui_auto.fixtures.taoffice_media_file import large_webm


FIXTURE = Path(__file__).resolve().parents[4] / "qa-ui-auto-tests/fixtures/taoffice/rollout-replay.webm"


def segment(data):
    offset = data.index(bytes.fromhex("18538067")) + 4
    width = next(n for n in range(1, 9) if data[offset] & (1 << (8 - n)))
    value = int.from_bytes(data[offset:offset + width], "big") & ((1 << (7 * width)) - 1)
    return offset, width, value


class LargeWebmTests(unittest.TestCase):
    def test_finite_segment_owns_padding_and_preserves_tracks_and_cue_offsets(self):
        source = FIXTURE.read_bytes()
        padded = large_webm(source)
        offset, width, value = segment(padded)
        old_offset, old_width, old_value = segment(source)
        self.assertEqual(offset + width + value, len(padded))
        self.assertGreater(len(padded), 32 * 1024 * 1024)
        self.assertEqual(padded[:offset], source[:old_offset])
        self.assertEqual(padded[offset + width:offset + width + old_value], source[old_offset + old_width:])
        self.assertEqual(padded[offset + width + old_value], 0xec)
        self.assertEqual(FIXTURE.read_bytes(), source)

    def test_unknown_segment_keeps_its_original_size_encoding(self):
        original = FIXTURE.read_bytes()
        offset, width, _ = segment(original)
        unknown = ((1 << (7 * width + 1)) - 1).to_bytes(width, "big")
        source = original[:offset] + unknown + original[offset + width:]
        padded = large_webm(source)
        self.assertEqual(padded[:len(source)], source)
        self.assertEqual(segment(padded)[2], (1 << (7 * width)) - 1)

    def test_rejects_truncated_sizes_and_mismatched_original_segment(self):
        original = FIXTURE.read_bytes()
        for source in [b"\x1a\x45\xdf\xa3", original[:-1], original + b"extra-root-data"]:
            with self.subTest(length=len(source)):
                with self.assertRaises(ValueError):
                    large_webm(source)


if __name__ == "__main__":
    unittest.main()
