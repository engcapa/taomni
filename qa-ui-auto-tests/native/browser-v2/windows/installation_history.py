"""Independent references from the 2026-12-28 Windows QA supply-chain record.

These identities predate the live controller pin. The larger payload was
tested with two different upgrade fixtures. A file count or candidate name
alone must never choose the set of controls that actually ran.
"""
from __future__ import annotations

from dataclasses import dataclass

from candidate import CLIENT, EXE, HOST

ORIGINAL = "candidate-1de3d69acd1cf1b3"
SUPERVISED = "candidate-d32a838da9586b96"
BUILDS = {
    ORIGINAL: "d925e2784e0f0be657fc5fd2ddd89ec2115a04488724e1fc5a121ad70b2680a7",
    SUPERVISED: "0b7dcc0cd1bb3a82656b32b1b73a4cdcffb398201290358098bf6f1c8953befe",
}


@dataclass(frozen=True)
class Reference:
    candidate: str
    package: str | None
    matrix: str | None = None
    update_log: str | None = None
    host_controls: bool = False
    legacy_package: bool = False
    interrupted: bool = False

    def pins(self, kind: str) -> dict[str, str | None]:
        pins = {"build.json": BUILDS[self.candidate], "package.json": self.package}
        if kind != "install":
            pins[kind + ".json"] = self.matrix
        if kind == "updates":
            pins["updates.log"] = self.update_log
        return pins


# Keep missing reference values explicit. Never compute a reference from the
# directory under review, even if all files in that directory agree.
ATTEMPTS = {
    "install-a98261e9d696ba1d": Reference(
        ORIGINAL, "d57fb434ab94cf06774b5732f53a49b440f6e74a4aaced61f9bcc73c3a6d308a",
        legacy_package=True,
    ),
    "faults-cb99446778b1048a": Reference(
        ORIGINAL, "24b6658ea86fb92b2a6e7d2a1864217ff2c9b797585125974b30cbb1cfcd8f01",
        "9a5a4b04e33ac83ffb8abb8f220e2a61c6c8157db2349969edfaeba9f1d5c0ae",
        legacy_package=True,
    ),
    "updates-d2f76e54fffe9e1a": Reference(ORIGINAL, None, interrupted=True),
    "updates-157199ca923cc099": Reference(
        ORIGINAL, "3f916c03ce3a396b379fe35ac443a7645167e4ca57be8f4a2595165252d7c0bf",
        "492bdcf1aebcc51dba4d9f17f3653da26148a89e0e85113f29a8a69a422ae3b1",
        "a8c3ad28faf3ee3e80c0a351ca29322a229b22890252df6b971772b5cdb403a4",
    ),
    "faults-08304d822e51d51f": Reference(
        SUPERVISED, "88294a03b6ae07ff4ce7514b81801cb1ae1074fb3851a1318058f1fc8fa433d3",
        "1efd956525b228f6e9b3c4b561efb32c53a2721c0e4b0ebe3742f3c5487407ff",
        host_controls=True,
    ),
    "updates-0dce3ce91aa24972": Reference(
        SUPERVISED, None,
        "2203925d871f6cd41dd10bac815d68d0b0243651d63d82f2b942d3cae924912b",
    ),
    "updates-1aa11e4095d49efb": Reference(
        SUPERVISED, "128c519710cca7308c4ccae05bb099eb2a79437643b1de1dd18edd2c58575d3a",
        "c0f7707c761b840dac9b02698c52e1dc66e8a9e0ba70c810c32bb19acb3cbb8f",
        "bc49b0df735134a5bec05a48a5a779f1b081917ec8a0c4b4e5640b4897bff23d",
        host_controls=True,
    ),
}


# Independently hashed repository blobs for the code that asserted preservation.
# A source match covers just these files. It does not identify the run's HEAD.
CONTROL_SOURCES = {
    ("faults", False): ("12438f50f5b9c5b2f62fdde32d6afcdd819fb08f", {
        "fault_matrix.py": "34ab44424b0d7d5e9f0f7cc316cddfd05864949f600b72f6f154936fffdcb09b",
    }),
    ("faults", True): ("e2c6ec4e39201acf56840a51a761cd26695fab9b", {
        "fault_matrix.py": "be610ddb87b97ed858b1ab5837b1d42575d8c963162f35f27914ea401b60313b",
    }),
    ("updates", False): ("d92e16dd96320912db832e1a687fa41ae3052cea", {
        "update_matrix.py": "61b42a3524c961a1bae95491bdd51d9b874808fc360cace67a6339a28f98e358",
        "cef_windows_qa.rs": "d841523dd2dcc5e51bc2e94a53a3f4b6feef78602b6c0c2c73cf893a243ce15e",
        "updates.rs": "650a40ca430afaf28a9934e4f41833e623d847c764cea094b09358c348eb4b45",
    }),
    ("updates", True): ("e2c6ec4e39201acf56840a51a761cd26695fab9b", {
        "update_matrix.py": "cedf805cdc6c091f1ebbe20b002ba96ef25fef818780e5c1c67ed1f9ba5aea8c",
        "cef_windows_qa.rs": "8db2b0cbeedc1d6a3f70e0267e4c7ea4c71e012afab255474aa5c0955dcb1143",
        "updates.rs": "abb5ad37b9aded86f6a0587b4c4f5089ce05cdb463c6835c030a88e77206afa8",
    }),
}


def expected_controls(kind: str, host: bool) -> dict[str, str]:
    """Independent historical expectations, including the Rust marker order."""
    if kind == "faults":
        return {
            "missingBootstrap": "missing staged file",
            **({"missingHost": "missing staged file"} if host else {}),
            "changedClient": "staging digest mismatch",
            "wrongMachine-" + EXE: "bootstrap is not Windows x64",
            **({"wrongMachine-" + HOST: "bootstrap is not Windows x64"} if host else {}),
            "wrongMachine-" + CLIENT: "expected Windows x86_64 DLL",
            "hardLink": "linked or special file",
            "junction": "linked staging entry",
            "insufficientReserve": "insufficient materialization space",
        }
    if kind == "updates":
        return {
            "missing": "entry-absent",
            "linked": "archive-link",
            "digest": "outer-digest",
            "client-bytes": "inner-digest",
            **({"missing-host": "host-absent"} if host else {}),
            "bootstrap-arm64": "bootstrap-machine",
            **({"host-arm64": "host-machine"} if host else {}),
            "client-arm64": "client-machine",
            "space": "insufficient-space",
        }
    if kind != "install":
        raise ValueError("Unknown installation control")
    return {}
