"""Exercise redaction and offline workload evidence without any network access."""
import hashlib
import unittest
from unittest.mock import Mock

from route_fixture import LocalChallenge, request
from tab_workload import ACTIONS, TABS, input_pixels, tab_pixels, verify_tabs


class LocalRelayTests(unittest.TestCase):
    def test_only_one_current_basic_answer_is_accepted(self):
        relay = LocalChallenge()
        events = []
        peer = Mock()
        self.assertFalse(relay.accepts(peer, [], events))
        challenge = peer.sendall.call_args.args[0]
        self.assertIn(b"407 Proxy Authentication Required", challenge)
        self.assertIn(relay.realm, challenge)
        self.assertNotIn(relay.expected, challenge)
        for bad in ([relay.expected, relay.expected], [b"Basic invalid"], [LocalChallenge().expected]):
            self.assertFalse(relay.accepts(peer, bad, events))
        self.assertTrue(relay.accepts(peer, [relay.expected], events))
        self.assertEqual(events, ["proxy-challenge", *(["unexpected-auth"] * 3), "proxy-authenticated"])

    def test_repeated_headers_are_preserved_for_rejection(self):
        peer = Mock()
        peer.recv.side_effect = [b"GET / HTTP/1.1\r\nProxy-author", b"ization: a\r\n",
                                 b"PROXY-AUTHORIZATION: b\r\n\r\n"]
        self.assertEqual(request(peer), (b"GET / HTTP/1.1", [b"a", b"b"]))
        for key in [b"Authorization", b" Proxy-Authorization", b"Proxy-Authorization "]:
            peer.recv.side_effect = [b"GET / HTTP/1.1\r\n" + key + b": a\r\n\r\n"]
            with self.assertRaises(ValueError):
                request(peer)

    def test_no_credit_for_stale_paints_missing_actions_or_unclosed_tabs(self):
        memory = {"processes": 4, "rssBytes": 1000, "privateBytes": 500}
        data = {"closed": list(range(2, TABS + 1)), "firstMs": [40] * (TABS - 1),
                "paints": [hashlib.sha256(tab_pixels(i)).hexdigest() for i in range(2, TABS + 1)],
                "inputMs": [30] * ACTIONS, "lastPaint": hashlib.sha256(input_pixels(ACTIONS)).hexdigest(),
                "memory": dict.fromkeys(["1", "5", "20", "afterInput"], memory)}
        verify_tabs(data)
        for key, bad in [("closed", data["closed"][:-1]), ("paints", data["paints"][::-1]),
                         ("inputMs", data["inputMs"][:-1]), ("firstMs", [float("nan")] * (TABS - 1)),
                         ("lastPaint", data["paints"][0]), ("memory", {"1": memory})]:
            with self.assertRaises(ValueError):
                verify_tabs({**data, key: bad})
