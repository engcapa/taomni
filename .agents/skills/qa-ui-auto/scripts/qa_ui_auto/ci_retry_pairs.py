"""Bound explicit manual rechecks to each original platform/mode/profile, not a cross product."""
from __future__ import annotations

from collections import Counter
from dataclasses import dataclass
import json
import re

PREFIX = "qa-retry-pairs-v1:"


def key(platform, mode, profile=""):
    return "/".join((platform, mode, profile)) if profile else "/".join((platform, mode))


def unique_object(items):
    result = {}
    for k, v in items:
        if k in result:
            raise ValueError("duplicate field in retry-pair selection")
        result[k] = v
    return result


@dataclass
class Pairs:
    source: dict
    requested: dict[str, set[str]]
    required: dict[str, set[str]]

    def receipt(self, entries):
        actual = Counter((key(e["platform_key"], e["mode"], e["linux_profile"]), c)
                         for e in entries for c in e["selected_ids"])
        expected = {(g, c) for g, ids in self.required.items() for c in ids}
        if set(actual) != expected or any(n != 1 for n in actual.values()):
            raise ValueError("requested retry pair or declared prerequisite unavailable, duplicated or expanded")
        # This is a selected-run scope, not a previous pass/fail certificate.
        # The dispatching owner verifies the referenced original receipts.
        return {
            "kind": "explicit-platform-case-pairs",
            "source_reference": self.source,
            "requested": {g: sorted(v) for g, v in sorted(self.requested.items())},
            "prerequisite_only": {g: sorted(v - self.requested[g]) for g, v in sorted(self.required.items())
                                  if v - self.requested[g]},
            "scope_only": True,
        }


def parse(args, requested, platforms, modes, profiles, dependencies, known, order):
    raw = getattr(args, "base", "") or ""
    exact = getattr(args, "exact_cases", False) is True
    if not raw.startswith(PREFIX):
        if raw.startswith("qa-retry-") or (raw and args.scope == "selected" and exact):
            raise ValueError("unknown exact retry selector; refusing an unpaired selection")
        return None
    if (args.scope != "selected" or getattr(args, "event_name", "") != "workflow_dispatch" or not exact
            or not requested or getattr(args, "features", "") or getattr(args, "tags", "")
            or getattr(args, "nightly_policy", False) or getattr(args, "module_profile", "default") != "default"):
        raise ValueError("paired retries require an exact, literal manual selected run; mandatory suites are unchanged")
    if len(raw.encode("utf-8")) > 48_000:
        raise ValueError("retry-pair selection is too large")
    try:
        spec = json.loads(raw[len(PREFIX):], object_pairs_hook=unique_object)
    except (ValueError, RecursionError) as exc:
        raise ValueError("invalid or duplicate retry-pair JSON") from exc
    if not isinstance(spec, dict) or set(spec) != {"from", "pairs"}:
        raise ValueError("invalid retry-pair selection fields")
    source, pairs = spec["from"], spec["pairs"]
    if (not isinstance(source, dict) or set(source) != {"run", "attempt", "head", "summary_sha256"}
            or type(source["run"]) is not int or not 0 < source["run"] < 2**63
            or type(source["attempt"]) is not int or not 0 < source["attempt"] <= 10000
            or not isinstance(source["head"], str) or not re.fullmatch(r"[0-9a-f]{40}", source["head"])
            or not isinstance(source["summary_sha256"], str)
            or not re.fullmatch(r"sha256:[0-9a-f]{64}", source["summary_sha256"])):
        raise ValueError("invalid fixed source reference for retry pairs")
    available = {key(p, m, profile) for p in platforms for m in modes
                 for profile in (profiles if p == "linux" and m == "native" else [""])}
    if not isinstance(pairs, dict) or not pairs or not set(pairs) <= available:
        raise ValueError("retry pair outside the requested platform/mode/Linux profile")
    requested_groups, required_groups, count = {}, {}, 0
    for group, ids in pairs.items():
        if (not isinstance(ids, list) or not ids or len(ids) > 512
                or any(not isinstance(i, str) or not re.fullmatch(r"TC-[A-Za-z0-9_-]{1,124}", i) for i in ids)):
            raise ValueError("invalid case list in retry pair selection")
        selected = set(ids)
        count += len(ids)
        if len(selected) != len(ids) or not selected <= known or count > 4096:
            raise ValueError("duplicate, unknown or excessive retry case IDs")
        requested_groups[group] = selected
        required_groups[group] = set(order(selected, dependencies, known))
    if set().union(*requested_groups.values()) != requested:
        raise ValueError("retry-pair case union must exactly match the literal case_ids input")
    return Pairs(source, requested_groups, required_groups)


def describe(receipt):
    if not receipt:
        return []
    n = sum(map(len, receipt["requested"].values()))
    extra = receipt["prerequisite_only"]
    lines = [f"Exact recheck only: {n} requested combinations; {sum(map(len, extra.values()))} required prerequisites.",
             "Unselected combinations were not run. A prior pass is not a pass on this commit."]
    lines.extend(f"- Required extra for `{group}`: " + ", ".join(ids) for group, ids in extra.items())
    return lines + [""]
