"""Exercise the fixture builder only; this suite never runs a browser or server."""
import base64
from html.parser import HTMLParser
import io
import unittest
import wave
from qa_ui_auto.fixtures import browser_pages


class Elements(HTMLParser):
    def __init__(self):
        super().__init__()
        self.nodes = []

    def handle_starttag(self, tag, attrs):
        self.nodes.append((tag, dict(attrs)))


class NativeControlsFixtureTest(unittest.TestCase):
    def test_real_and_stub_page_agree_on_title_and_controls_are_local(self):
        text = browser_pages.page("/interactions", "http://127.0.0.1", "unit")
        self.assertIn("<title>" + browser_pages.PAGES["/interactions"][0] + "</title>", text)
        doc = Elements()
        doc.feed(text)
        self.assertEqual([a["href"].split("?")[0] for tag,a in doc.nodes if tag == "a"],
                         ["/a", "/interactions/auth"])
        self.assertTrue({"dialog", "full", "choose", "drop", "autostate"}.issubset(
            {attrs.get("id") for _,attrs in doc.nodes}))
        self.assertFalse(any(tag in {"form", "iframe"} for tag,_ in doc.nodes))
        for api in ["fetch(", "XMLHttpRequest", "FileReader", "getAsFile(", ".files[0]"]:
            self.assertNotIn(api, text)

    def test_media_is_embedded_valid_silent_unmuted_audio_without_network_or_codec(self):
        doc = Elements()
        doc.feed(browser_pages.page("/interactions", "", ""))
        player, = [a for tag,a in doc.nodes if tag == "audio"]
        self.assertNotIn("muted", player)
        self.assertTrue(player["src"].startswith("data:audio/wav;base64,"))
        with wave.open(io.BytesIO(base64.b64decode(player["src"].split(",")[1]))) as f:
            self.assertEqual((f.getnchannels(), f.getframerate(), f.getsampwidth()), (1,8000,1))
            self.assertEqual(f.readframes(f.getnframes()), b"\x80"*1600)
