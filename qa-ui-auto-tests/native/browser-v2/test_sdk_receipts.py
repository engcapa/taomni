"""Reject cross-case, cross-build and repeated SDK experiment inputs."""
from copy import deepcopy
import unittest

import sdk_receipts as observer
from sdk_receipts import bundle


class SignedDesktop(unittest.TestCase):
    def test_exact_evidence_names_and_pins(self):
        left = "cpu=cef-sdk6@" + "a" * 64
        right = "upgrade=cef-switch1@" + "b" * 64
        both = left + "," + right
        self.assertEqual(observer.selection(both).keys(), {"cpu", "upgrade"})
        for invalid in (left, right, both + "," + left, both.replace("cpu=", "desktop="),
                        both.replace("cef-sdk6", "cef-switch1"), both.replace("cef-sdk6", "../cef-sdk6"),
                        both.replace("b" * 64, "a" * 64), both.replace("b" * 64, "b" * 65)):
            with self.assertRaises(ValueError):
                observer.selection(invalid)

    def test_same_archive_and_core_with_different_ephemeral_signing_keys(self):
        entry = dict(qaDesktop="desktop", archives="core", sources={"source": 1}, rustc="compiler",
                     inventory=bundle.CPU.inventory, harness="observer", owner="cpu")
        main = dict(desktop=entry, inventory=bundle.CPU.inventory, sources={}, sdk={},
                    base=dict(version=bundle.CPU.version, sha256=bundle.CPU.archive, envelopeSha256="first"),
                    qaPublicKeySha256="one", installer=dict(sha256="installer"))
        switch = dict(update=dict(sha256=bundle.CPU.archive, envelopeSha256="second"),
                      qaPublicKeySha256="two", installer=dict(sha256="installer"), sources={}, sdk={},
                      linked="paired", stages=[dict(desktop=dict(entry, owner="paired")) for _ in range(3)])
        self.assertEqual(observer.bind(main, switch), "desktop")
        for extra in ("passed", "admitted", "offlineMappings", "standalonePassed"):
            with self.assertRaises(ValueError):
                observer.bind({**main, extra: True}, switch)
        for key in entry:
            altered = deepcopy(switch)
            altered["stages"][1]["desktop"][key] = "cpu" if key == "owner" else "bad"
            with self.assertRaises(ValueError):
                observer.bind(main, altered)
        for bad in (dict(linked="changed"), dict(qaPublicKeySha256="one"), dict(installer=dict(sha256="mismatch")),
                    dict(update=main["base"]), dict(sources={"stale": "input"}), dict(sdk={"extra": 1})):
            with self.assertRaises(ValueError):
                observer.bind(main, dict(switch, **bad))

    def test_blank_comparison_cannot_claim_a_page_or_omit_a_recovery(self):
        closed = dict(sandboxGatePassed=False, fixtureReleased=False)
        cpu = dict(**closed, desktopReadPixels=True, reopened=3,
                   tracked=dict.fromkeys(observer.OPERATIONS, 18), guards=dict.fromkeys(observer.OPERATIONS, True),
                   nestedZygoteSamples=dict.fromkeys(observer.OPERATIONS, 3))
        update = dict(**closed, retained=True, stableDesktop="f" * 64, stableProfile="e" * 64, launches=[
            dict(version=p.version, stage=k, desktopReadPixels=p == bundle.CPU, nestedZygoteSamples=3)
            for k, p in (("original", bundle.DISPLAY), ("upgraded", bundle.CPU), ("restored", bundle.DISPLAY))
        ])
        self.assertIs(observer.observations(cpu, update)["fixtureReleased"], False)
        for bad in (dict(reopened=2), dict(guards={}), dict(fixtureReleased=True),
                    dict(sandboxGatePassed=True), dict(desktopReadPixels=False),
                    dict(nestedZygoteSamples={**cpu["nestedZygoteSamples"], "kill-engine": 2})):
            with self.assertRaises(ValueError):
                observer.observations(dict(cpu, **bad), update)
        for bad in (dict(stableProfile=""), dict(stableDesktop=""), dict(launches=update["launches"][::-1]), dict(retained=False),
                    dict(fixtureReleased=True), dict(sandboxGatePassed=True)):
            with self.assertRaises(ValueError):
                observer.observations(cpu, dict(update, **bad))


if __name__ == "__main__":
    unittest.main()
