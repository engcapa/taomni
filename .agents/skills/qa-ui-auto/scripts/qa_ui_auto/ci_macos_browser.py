"""Use a separate checkout for every browser shard sharing a hosted macOS allocation."""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import sys

from ci_live_shards import GitHubArtifacts
from .ci_macos_distribution import balance_previews
from .ci_sharding import MATRIX_FIELDS, validate_partition
from .ci_signed_inputs import MODULES, input_paths
from .ci_wait_exports import wait_for_exports

_PREVIEWS = {f"taoffice-{slug}" for slug in (
    "excel", "image", "pdf", "ppt", "project", "video", "visio", "word",
)}
HOSTED_PREVIEWS = _PREVIEWS - {"taoffice-project", "taoffice-video"}
_SERIAL = {"ssh", "ssh_posix", "vnc"}
_MAX_PAIR_SECONDS = 4 * 60 * 60


def pair_browser(plan, workflow_sha):
    """Keep three parallel shards and one fixture shard on two sequential queues."""
    if (plan["scope"] != "all" or plan["head"] != workflow_sha
            or not re.fullmatch(r"[0-9a-f]{40}", workflow_sha or "")
            or plan["macos_runner"] not in {"macos-15", "macos-26"}
            or plan.get("paired_selection") or plan.get("module_profile")):
        return []
    rows = [e for e in plan["entries"] if e["platform_key"] == "macos" and e["mode"] == "browser"]
    if len(rows) != 4 or {e["id"] for e in rows} != {f"macos-browser-shard-{i}" for i in range(1, 5)}:
        return []
    parallel, serial = [], []
    for e in rows:
        if (e["runner"] != plan["macos_runner"] or e["arch"] != "ARM64" or e["build_id"]
                or e["group_id"] != "macos-browser" or not e["selected_ids"]
                or not 0 < e["estimated_seconds"] <= _MAX_PAIR_SECONDS):
            return []
        caps = set(e["capabilities"])
        if e["workers"] == 2 and caps <= _PREVIEWS:
            parallel.append(e)
        elif e["workers"] == 1 and caps and caps <= _SERIAL:
            serial.append(e)
        else:
            return []
    if len(parallel) != 3 or len(serial) != 1:
        return []
    parallel.sort(key=lambda e: (-e["estimated_seconds"], e["id"]))
    # The fixture shard comes last on its runner. No SSH account or VNC
    # service is ever shared by concurrent browser shards.
    def matrix(entry):
        return {k: entry[k] for k in MATRIX_FIELDS}
    paired = []
    for first, second in ((parallel[0], serial[0]), (parallel[1], parallel[2])):
        if first["estimated_seconds"] + second["estimated_seconds"] > _MAX_PAIR_SECONDS:
            return []
        paired.append({**matrix(first), "followup": matrix(second)})
    return paired


def pair_native_browser(plan, workflow_sha):
    """Assign one independent browser follow-up per native VM in the full ARM64 layout."""
    browser = pair_browser(plan, workflow_sha)
    if not browser or plan.get("native_release") is not True:
        return []
    builds = [b for b in plan["builds"] if b["platform_key"] == "macos"]
    if (len(builds) != 1 or builds[0]["id"] != "native-build-macos-arm64-release"
            or builds[0]["profile"] != "release" or builds[0]["arch"] != "ARM64"
            or builds[0]["runner"] != plan["macos_runner"]):
        return []
    native = [e for e in plan["entries"] if e["mode"] == "native" and e["platform_key"] == "macos"]
    if len(native) != 4:
        return []
    signed = []
    for index, row in enumerate(native):
        if (row["id"] != f"macos-native-shard-{index + 1}" or row["group_id"] != "macos-native"
                or row["shard_count"] != 4 or row["shard_index"] != index or row["workers"] != 1
                or row["arch"] != "ARM64" or row["runner"] != plan["macos_runner"]
                or row["build_id"] != builds[0]["id"] or "release" not in row["capabilities"]
                or not row["selected_ids"] or not 0 < row["estimated_seconds"] <= _MAX_PAIR_SECONDS):
            return []
        if any(cap.startswith("signed-") for cap in row["capabilities"]):
            signed.append(row)
    if len(signed) != 2:
        return []
    # Keep the serial SSH/VNC browser fixture off hosts that already used
    # those services. The other browsers need only their preview frontends.
    isolated = next((e for e in signed if not set(e["capabilities"]) &
                     (_SERIAL | {"ssh_features", "ard"})), None)
    if not isolated:
        return []
    second = [e for e in plan["entries"] if e["platform_key"] == "macos" and e["mode"] == "browser"]
    second.sort(key=lambda e: (e["workers"], -e["estimated_seconds"], e["id"]))
    order = [isolated] + sorted((e for e in native if e is not isolated),
                               key=lambda e: (e["estimated_seconds"], e["id"]))
    result = []
    for first, followup in zip(order, second, strict=True):
        if first["estimated_seconds"] + followup["estimated_seconds"] > _MAX_PAIR_SECONDS:
            return []
        row = {k: first[k] for k in MATRIX_FIELDS}
        row["followup"] = {k: followup[k] for k in MATRIX_FIELDS}
        result.append(row)
    return result


# Only the first unsigned shard has no mobile/updater installation, signed
# package or legacy installer to preserve across the producer's clean checkout.
_PRODUCER_CAPS = {"clickhouse", "display", "java", "java-bundles", "java-real-project",
                  "legacy-mail-imap", "mysql", "rdp", "release", "secret-service", "ssh",
                  "ssh_features", "ssh_posix", "vnc", "x11_session"}


def producer_pair(plan, sha):
    """Select an existing pair for the unprivileged producer without reallocating cases."""
    pairs = pair_native_browser(plan, sha)
    primary = next((row for row in pairs if row["id"] == "macos-native-shard-1"), None)
    if (not primary or not set(primary["capabilities"]) <= _PRODUCER_CAPS
            or primary["followup"]["workers"] != 2 or not plan.get("groups")):
        return None
    try:
        validate_partition(plan["groups"], plan["entries"])
    except ValueError:
        return None
    native = [e for e in plan["entries"] if e["platform_key"] == "macos" and e["mode"] == "native"]
    caps = sorted({cap for e in native for cap in e["capabilities"]})
    build = next(b for b in plan["builds"] if b["platform_key"] == "macos")
    if build["capabilities"] != caps or any(e["build_id"] != build["id"] for e in native):
        return None
    for row in native:
        if (set(row["case_digests"]) != set(row["selected_ids"])
                or not all(re.fullmatch(r"[a-f0-9]{64}", v) for v in row["case_digests"].values())):
            return None
    return dict(primary, profile=build["profile"], build_capabilities=caps)


def signed_sequence(plan, sha):
    """Run both signed pairs on one unprivileged VM, leaving 3h for setup and variance."""
    if not producer_pair(plan, sha):
        return None
    pairs = {row["id"]: row for row in pair_native_browser(plan, sha)}
    first, second = (pairs[f"macos-native-shard-{n}"] for n in (3, 4))
    common = {"display", "rdp", "release", "signed-roster"}
    # First-upgrade and VNC fixtures run only in the original job. The
    # clean second checkout provisions the legacy installer and voice data.
    layouts = (
        (first, common | {"first-upgrade-installer", "vnc"}, {"signed-local-vnc", "signed-rdp"}),
        (second, common | {"legacy-installer"}, set()),
    )
    for row, required, missing in layouts:
        caps = set(row["capabilities"])
        modules = MODULES.keys() - missing
        variants = {f"{cap}-lifecycle" for cap in modules}
        if caps - variants != required | modules or len(caps) != len(row["capabilities"]):
            return None
    if (first["followup"]["workers"] != 2 or second["followup"]["workers"] != 1
            or set(second["followup"]["capabilities"]) != _SERIAL):
        return None
    entries = {e["id"]: e for e in plan["entries"]}
    seconds = sum(entries[row["id"]]["estimated_seconds"]
                  for pair in (first, second) for row in (pair, pair["followup"]))
    if seconds > 3 * 60 * 60:
        return None
    return dict(first, next_pair=second)


def initial_sequences(plan, sha):
    """Attach the two signed pairs to separate unprivileged ARM64 allocations."""
    sequence = signed_sequence(plan, sha)
    if not sequence:
        return None
    producer = producer_pair(plan, sha)
    peer, = [row for row in pair_native_browser(plan, sha) if row["id"] == "macos-native-shard-2"]
    if not set(peer["capabilities"]) <= _PRODUCER_CAPS | {"ard", "audio", "mobile", "updater"}:
        return None
    first = sequence.copy()
    second = first.pop("next_pair")
    # Reserve an hour for runtime/host production. Give its runner the
    # shorter serial browser fixture. The other runner starts on runtime
    # export and can handle the longer parallel browser shard.
    # Both browser shards on the peer use only preview frontends. Run
    # them before mobile, screen sharing and the native service fixtures.
    # The producer still runs its serial SSH/VNC browser fixture last.
    result = (dict(producer, next_pair=second), dict(peer, next_pair=first, browsers_first=True))
    entries = {row["id"]: row for row in plan["entries"]}
    for allocation, reserve in zip(result, (3600, 0), strict=True):
        rows = [row for pair in (allocation, allocation["next_pair"]) for row in (pair, pair["followup"])]
        if reserve + sum(entries[row["id"]]["estimated_seconds"] for row in rows) > 5 * 3600:
            return None
    return result


def host_sequences(plan, sha):
    return balance_previews(plan, initial_sequences(plan, sha))


def expected_producer(plan, sha, matrix):
    if "next_pair" in matrix:
        sequences = host_sequences(plan, sha)
        return sequences[0] if sequences else None
    return producer_pair(plan, sha)


def verify_pair(plan, pair, sha, run, attempt):
    if "next_pair" in pair or pair.get("browsers_first"):
        expected = [signed_sequence(plan, sha), *(host_sequences(plan, sha) or ())]
    elif pair.get("additional_preview"):
        expected = [row["followup"] for row in (host_sequences(plan, sha) or ())
                    if row.get("followup", {}).get("additional_preview")]
    elif "build_capabilities" in pair:
        expected = [producer_pair(plan, sha)]
    else:
        expected = pair_native_browser(plan, sha) if pair.get("mode") == "native" else pair_browser(plan, sha)
    if (plan["run_id"], plan["attempt"]) != (run, attempt) or pair not in expected:
        raise ValueError("macOS browser pair differs from the original selection or workflow invocation")


def wait_previews(client: GitHubArtifacts, plan: dict, shard: dict, key: str, *,
                  timeout=60 * 60, **options) -> None:
    if not key:
        raise ValueError("missing preview artifact key")
    required = {
        f"{slug}-browser-{key}": f"{slug}-browser-frontend / frontend"
        for slug in HOSTED_PREVIEWS.intersection(shard["capabilities"])
    }
    wait_for_exports(client, plan, required, timeout=timeout, **options)


def verify_context(env):
    if (env["RUNNER_OS"] != "macOS" or env["RUNNER_ARCH"] != "ARM64"
            or env["QA_WORKFLOW_SHA"] != env["GITHUB_SHA"] or env.get("QA_FIRST_RELEASE_RUN")
            or not re.fullmatch(r"[a-f0-9]{32}", env["QA_ARTIFACT_KEY"])):
        raise ValueError("expected a same-source ARM64 signed sequence")


def verify_first(pair, env):
    """Only verified peers may run independent previews before native services."""
    verify_context(env)
    if pair.get("browsers_first") is not True or pair["id"] not in {"macos-native-shard-2", "macos-native-shard-3"}:
        raise ValueError("expected an ARM64 consumer with previews first")
    previews = [pair["followup"]]
    if "next_pair" in pair:
        previews.append(pair["next_pair"]["followup"])
    elif "followup" in pair["followup"]:
        previews.append(pair["followup"]["followup"])
    for preview in previews:
        if preview["workers"] != 2 or not set(preview["capabilities"]) <= _PREVIEWS:
            raise ValueError("early browsers must not own shared service fixtures")


def verify_next(pair, env, root):
    """Check that every module and fixture will be downloaded into a clean directory."""
    verify_context(env)
    if "next_pair" not in pair:
        raise ValueError("expected a second native entry after the clean checkout")
    paths = input_paths(root)
    paths["QA_LEGACY_INSTALLER_DIR"] = root / "legacy-installer-input"
    # An unsigned initial shard has no module paths. Only a verified
    # assignment may create them, after the clean checkout was checked.
    configure = pair["id"] in {"macos-native-shard-1", "macos-native-shard-2"}
    for name, path in paths.items():
        expected = None if configure else str(path)
        if env.get(name) != expected or path.exists() or path.is_symlink():
            raise ValueError(f"stale or mismatched native input: {name}")
    if configure:
        with open(env["GITHUB_ENV"], "a", encoding="utf-8") as stream:
            for name, path in paths.items():
                print(f"{name}={path}", file=stream)


def main():
    env = os.environ
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_bytes())
    pair = json.loads(env["QA_BROWSER_PAIR"])
    verify_pair(plan, pair, env["GITHUB_SHA"], env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"])
    if sys.argv[1:] == ["verify-first"]:
        verify_first(pair, env)
        return
    if sys.argv[1:] == ["verify-next"]:
        verify_next(pair, env, Path("qa-ui-auto-report").resolve())
        return
    if sys.argv[1:]:
        raise SystemExit("expected no arguments, verify-first or verify-next")
    if pair["mode"] == "native" or pair.get("additional_preview"):
        client = GitHubArtifacts(env["GITHUB_REPOSITORY"], plan["run_id"])
        wait_previews(client, plan, pair["followup"], env["QA_ARTIFACT_KEY"])


if __name__ == "__main__":
    main()
