"""Plan target-local package producers and native admission without changing selection."""
from __future__ import annotations

from collections import Counter
import json
import os
from pathlib import Path
import re

from .ci_macos_browser import (
    HOSTED_PREVIEWS, initial_sequences, pair_browser, pair_native_browser, producer_pair, signed_sequence,
)
from .ci_macos_distribution import balance_previews
from .ci_sharding import MATRIX_FIELDS, retained_arm64_runtime
from .ci_signed_inputs import MODULES

APPLE_HOSTS = {"calculator", "taoffice-excel", "taoffice-video", "rdp-server"}
FRONTEND_ONLY = {"taoffice-pdf", "taoffice-word", "taoffice-ppt", "taoffice-visio", "taoffice-image"}
PLATFORMS = ("linux", "windows", "macos")


def producers(builds, platform, key, pinned_mail):
    """Deduplicate runtime profiles. Keep all target builds for lifecycle and roster flags."""
    required = {cap for b in builds if b["platform_key"] == platform for cap in b["capabilities"]}
    if pinned_mail and platform == "linux":
        required.discard("signed-mail")
    rows = {}
    for cap, (suffix, module, template) in MODULES.items():
        if cap not in required:
            continue
        caller = template.format(os=platform)
        rows[cap] = {
            "caller": caller if "{os}" in template else f"{caller}-{platform}",
            "module": module,
            "key": key if cap == "signed-module" else f"{key}-{suffix}",
            "apple": platform == "macos" and module in APPLE_HOSTS,
        }
    return rows


def macos_batch(plan, key, workflow_sha):
    """Share Cargo intermediates on one unprivileged ARM64 VM for full same-source runs."""
    runner = plan["macos_runner"]
    if (plan["scope"] != "all" or runner not in {"macos-15", "macos-26"}
            or plan["head"] != workflow_sha or not re.fullmatch(r"[0-9a-f]{40}", workflow_sha)):
        return {}
    builds = [b for b in plan["builds"] if b["platform_key"] == "macos"]
    if any(b["arch"] != "ARM64" or b["runner"] != runner for b in builds):
        raise ValueError("macOS builds do not match the selected ARM64 runner")
    if len(builds) != 1:
        return {}
    caps = {cap for build in builds for cap in build["capabilities"]}
    result = {}
    for cap, row in producers(builds, "macos", key, False).items():
        slug = row["module"]
        if slug in FRONTEND_ONLY:
            continue
        result[slug] = {
            "target": "aarch64-apple-darwin", "platform": "darwin-aarch64",
            "host_package": "taomni-hello-plugin" if slug == "hello-plugin" else f"taomni-plugin-{slug}",
            "key": row["key"], "legacy_roster": cap == "signed-module" and "signed-roster" in caps,
            "lifecycle": cap == "signed-module" or f"{cap}-lifecycle" in caps,
        }
    return result if len(result) > 1 else {}


def linux_waves(plan, native, primary, signed):
    """Use the four slots released by frontend contracts for a second long wave.

    Each matrix first runs four package-independent jobs. Its remaining
    consumers still resolve their own exact packages at execution time.
    """
    if plan["scope"] != "all" or len(primary) < 8 or len(signed) != 8:
        return primary, signed, [], []
    profiles = Counter(row["linux_profile"] for row in primary[:8])
    seconds = {e["id"]: e["estimated_seconds"] for e in native}
    if (len(profiles) != 4 or set(profiles.values()) != {2}
            or Counter(row["linux_profile"] for row in signed) != profiles
            or any(not row["id"].endswith("-dual-display") for row in primary[8:])
            or seconds[primary[7]["id"]] < max(3600, seconds[signed[0]["id"]])):
        return primary, signed, [], []
    browser = [e for e in plan["entries"] if e["mode"] == "browser" and e["platform_key"] != "macos"]
    if (len(browser) >= 3 and max(e["estimated_seconds"] / e["workers"] for e in browser)
            < seconds[primary[7]["id"]] / 2):
        # After the non-Mac browsers finish, at most 11 Linux native jobs
        # leave room in the 20-job pool for four Windows and five Mac jobs.
        # Move the three longest signed rows up. Keep all long rows first.
        first = primary[:4] + signed[3:5] + primary[8:]
        second = primary[4:8] + signed[5:]
        return first, [], second, signed[:3]
    first = primary[:4] + signed[:4] + primary[8:]
    second = primary[4:8] + signed[4:]
    return first, [], second, []


def browser_waves(plan, linux):
    """Let the three Linux browser slots feed signed shards independently of Windows."""
    if plan["scope"] != "all" or len(linux.get("after_browser", ())) != 3:
        return [], []
    rows = [e for e in plan["entries"] if e["mode"] == "browser" and e["platform_key"] != "macos"]
    if Counter(row["platform_key"] for row in rows) != {"linux": 5, "windows": 6}:
        return [], []
    result = []
    for platform in ("linux", "windows"):
        entries = [row for row in rows if row["platform_key"] == platform]
        # The two matrices share the same six immutable frontend inputs.
        # Keep the original caller and conditional gates for every other layout.
        if not HOSTED_PREVIEWS <= {c for entry in entries for c in entry["capabilities"]}:
            return [], []
        if platform == "linux":
            entries.sort(key=lambda row: (-row["estimated_seconds"] / row["workers"], row["id"]))
        result.append([{k: row[k] for k in MATRIX_FIELDS} for row in entries])
    return result[0], result[1]


def lanes(plan, platform, key, pinned_mail=False):
    packages = producers(plan["builds"], platform, key, pinned_mail)
    native = sorted((e for e in plan["entries"] if e["mode"] == "native"
                     and e["platform_key"] == platform),
                    key=lambda e: (-e["estimated_seconds"], e["id"]))
    primary = []
    extra = []
    for entry in native:
        row = {k: entry[k] for k in MATRIX_FIELDS}
        signed = packages.keys() & set(entry["capabilities"])
        if plan["scope"] != "selected" and signed:
            extra.append(row)
        else:
            primary.append(row)

    # A producer may gate the extra matrix only if EVERY shard in it needs
    # that exact target. Other modules are still checked by the shard itself.
    common = set(packages) if primary and extra else set()
    for row in extra:
        common.intersection_update(row["capabilities"])
    if not common:
        primary = [{k: e[k] for k in MATRIX_FIELDS} for e in native]
        extra = []
    queues = {}
    if platform == "linux":
        primary, extra, queues["overlap"], queues["after_browser"] = linux_waves(plan, native, primary, extra)
    return {
        **queues,
        "early": primary,
        "extra": extra,
        "shared": [v for cap, v in packages.items() if cap in common],
        "independent": [v for cap, v in packages.items() if cap not in common],
    }


def attach_browsers(plan, sha, groups):
    """Only co-locate when the two native matrices cover all four original rows."""
    if len(groups["early"]) != 2 or len(groups["extra"]) != 2:
        return False
    pairs = pair_native_browser(plan, sha)
    if not pairs:
        return False
    original = {row["id"]: row for row in groups["early"] + groups["extra"]}
    if {r["id"]: {k: r[k] for k in MATRIX_FIELDS} for r in pairs} != original:
        return False
    by_id = {row["id"]: row for row in pairs}
    for name in ("early", "extra"):
        groups[name] = [by_id[row["id"]] for row in groups[name]]
    return True


def reserve_producer(plan, sha, groups):
    """Remove exactly the two entries already bound to the build runner."""
    primary = producer_pair(plan, sha)
    if primary and len(groups["early"]) == 2:
        expected = {k: primary[k] for k in (*MATRIX_FIELDS, "followup")}
        if expected in groups["early"]:
            groups["early"].remove(expected)
            return primary
    return None


def apple_recipes(shared, batch):
    """Only one complete set of shared, staged business hosts uses the Apple signing job."""
    selected = [row for row in shared if row["apple"]]
    if len(selected) != len(APPLE_HOSTS) or {r["module"] for r in selected} != APPLE_HOSTS:
        return {}
    recipes = {}
    for row in selected:
        slug = row["module"]
        target = batch.get(slug)
        if (not target or row["key"] != target["key"] or target["legacy_roster"]
                or target["platform"] != "darwin-aarch64" or target["target"] != "aarch64-apple-darwin"
                or target["host_package"] != f"taomni-plugin-{slug}"):
            return {}
        recipes[slug] = target
    return recipes


def combine_signed_pairs(plan, sha, groups, first_release_run):
    """Reduce two simultaneous ARM64 requests only for the complete, pinned layout."""
    if first_release_run or len(groups["extra"]) != 2:
        return False
    combined = signed_sequence(plan, sha)
    if not combined:
        return False
    original = combined.copy()
    second = original.pop("next_pair")
    if sorted(groups["extra"], key=lambda row: row["id"]) != [original, second]:
        return False
    groups["extra"] = [combined]
    return True


def attach_signed_pairs(plan, sha, groups, primary, recipes):
    """Use early consumers only with a matching branch runtime and exact assignments."""
    if not recipes or len(groups["early"]) != 1 or len(groups["extra"]) != 1:
        return None
    if not retained_arm64_runtime({"capabilities": primary["build_capabilities"]}, recipes):
        return None
    assignments = initial_sequences(plan, sha)
    if not assignments:
        return None
    build, peer = assignments
    original = groups["extra"][0].copy()
    second = original.pop("next_pair", None)
    expected_peer = dict(groups["early"][0], next_pair=original, browsers_first=True)
    if build != dict(primary, next_pair=second) or peer != expected_peer:
        return None
    build, *consumers = balance_previews(plan, assignments)
    groups["early"] = consumers
    groups["extra"] = []
    return build


def main():
    plan = json.loads(Path("qa-ui-auto-report/selection.json").read_text(encoding="utf-8"))
    batch = macos_batch(plan, os.environ["QA_ARTIFACT_KEY"], os.environ.get("GITHUB_SHA", ""))
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as out:
        payload = json.dumps(batch, separators=(",", ":")) if batch else ""
        print(f"macos_batch={payload}", file=out)
        print(f"macos shared compilation: {len(batch)} hosts")
        pairs = pair_browser(plan, os.environ["GITHUB_SHA"]) if batch else []
        paired = json.dumps({"include": pairs}, separators=(",", ":")) if pairs else ""
        print(f"macos_browser_pairs={paired}", file=out)
        print(f"macos paired browser allocations: {len(pairs)}")
        for platform in PLATFORMS:
            groups = lanes(plan, platform, os.environ["QA_ARTIFACT_KEY"],
                           os.environ["QA_PINNED_MAIL"] == "true")
            if platform == "linux":
                linux, windows = browser_waves(plan, groups)
                for name, rows in (("linux_browser", linux), ("windows_browser", windows)):
                    value = json.dumps({"include": rows}, separators=(",", ":")) if rows else ""
                    print(f"{name}={value}", file=out)
            if platform == "macos":
                attached = bool(batch) and attach_browsers(plan, os.environ["GITHUB_SHA"], groups)
                primary = None
                if attached and os.environ.get("QA_INLINE_HOSTS") == "true":
                    primary = reserve_producer(plan, os.environ["GITHUB_SHA"], groups)
                signing = bool(primary and apple_recipes(groups["shared"], batch))
                print(f"macos_apple_batch={str(signing).lower()}", file=out)
                print(f"macos native shard on build host: {primary['id'] if primary else 'none'}")
                print(f"macos_native_browser={str(attached).lower()}", file=out)
                combined = signing and combine_signed_pairs(
                    plan, os.environ["GITHUB_SHA"], groups, os.environ.get("QA_FIRST_RELEASE_RUN", ""))
                if combined:
                    recipes = set(os.environ.get("QA_ARM64_REUSE", "").split(",")) - {""}
                    primary = attach_signed_pairs(plan, os.environ["GITHUB_SHA"], groups, primary, recipes) or primary
                producer = json.dumps({"include": [primary]}, separators=(",", ":")) if primary else ""
                print(f"macos_host_matrix={producer}", file=out)
                allocations = len(groups["early"]) + len(groups["extra"]) + int(bool(primary))
                print(f"macos native allocations with browser followups: {allocations if attached else 0}")
            for name, rows in groups.items():
                if platform == "macos" and name in {"shared", "independent"}:
                    for row in rows:
                        row["staged"] = row["module"] in batch
                value = json.dumps({"include": rows}, separators=(",", ":")) if rows else ""
                print(f"{platform}_{name}={value}", file=out)
                print(f"{platform} {name}: {len(rows)}")


if __name__ == "__main__":
    main()
