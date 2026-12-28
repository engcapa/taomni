"""GitHub QA planning and evidence aggregation; execution stays in the QA runner."""
from __future__ import annotations

import argparse
from collections import Counter
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import yaml

from .feature_catalog import load_features
from .linux_profiles import DEFAULT_LINUX_PROFILE, LINUX_PROFILES, profile_support
from . import ci_retry_pairs, module_profile
from .module_qa_versions import LIFECYCLE_CASES
from .nightly import (DEFAULT_SAMPLE_PERCENT, DEFAULT_WINDOWS_NIGHTS, WEEKDAYS,
                      night_label, platforms_for_night, select as nightly_select,
                      windows_enabled)
from .provenance import execution_identity, input_digest
from .testcase import discover
from .verification import browser_support, native_support, plan as impact_plan

PLATFORMS = {"linux": ("Linux", "ubuntu-24.04", "X64"),
             "windows": ("Windows", "windows-2025", "X64"),
             "macos": ("macOS", "macos-15", "ARM64")}
MACOS_RUNNERS = {"macos-15": "ARM64", "macos-15-intel": "X64", "macos-26": "ARM64"}
POLICY = Path("qa-ui-auto-tests/ci/policy.yaml")
DEPENDENCIES = Path("qa-ui-auto-tests/ci/dependencies.yaml")


def csv(value: str) -> list[str]:
    return list(dict.fromkeys(part.strip() for part in value.split(",") if part.strip()))


def git(*args: str) -> str:
    return subprocess.check_output(["git", *args]).decode("utf-8").strip()


def commit(ref: str) -> str:
    return git("rev-parse", "--verify", "--end-of-options", ref + "^{commit}")


def write_json(path: Path, value: object) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(value, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def selection_digest(manifest: dict) -> str:
    return hashlib.sha256(json.dumps(manifest, sort_keys=True, separators=(",", ":")).encode()).hexdigest()


def diff_paths(base: str, head: str) -> tuple[str, list[str]]:
    ancestor = git("merge-base", base, head)
    raw = subprocess.check_output(["git", "diff", "--name-status", "-z", "-M", ancestor, head])
    fields = iter(raw.decode("utf-8").rstrip("\0").split("\0") if raw else [])
    paths = set()
    for status in fields:
        paths.add(next(fields))
        if status.startswith(("R", "C")):
            paths.add(next(fields))
    return ancestor, sorted(paths)


def dependency_order(ids: set[str], dependencies: dict, known: set[str]) -> list[str]:
    ordered, active, done = [], set(), set()

    def visit(case_id):
        if case_id not in known:
            raise ValueError(f"unknown case/dependency: {case_id}")
        if case_id in active:
            raise ValueError(f"case dependency cycle at {case_id}")
        if case_id in done:
            return
        active.add(case_id)
        for previous in dependencies.get(case_id, []):
            visit(previous)
        active.remove(case_id)
        done.add(case_id)
        ordered.append(case_id)

    for case_id in sorted(ids):
        visit(case_id)
    return ordered


def capabilities(cases, mode: str) -> list[str]:
    result = set()
    for case in cases:
        fixtures = set(case.fixtures)
        if mode == "browser" and "taoffice-pdf" in case.tags:
            result.add("taoffice-pdf")
        if mode == "browser" and "taoffice-excel" in case.tags:
            result.add("taoffice-excel")
        if mode == "browser" and "taoffice-word" in case.tags:
            result.add("taoffice-word")
        if mode == "browser" and "taoffice-project" in case.tags:
            result.add("taoffice-project")
        if mode == "browser" and "taoffice-ppt" in case.tags:
            result.add("taoffice-ppt")
        if mode == "browser" and "taoffice-visio" in case.tags:
            result.add("taoffice-visio")
        if mode == "browser" and "taoffice-video" in case.tags:
            result.add("taoffice-video")
        if mode == "browser" and "taoffice-image" in case.tags:
            result.add("taoffice-image")
        if mode == "native" and "mobile_service" in fixtures:
            result.add("mobile")
        if fixtures & {"ssh_required", "sftp_required"}:
            result.add("ssh")
        if "ssh_posix_required" in fixtures:
            result.add("ssh_posix")
        if "ssh_features_required" in fixtures:
            result.add("ssh_features")
        if "x11_session_required" in fixtures:
            result.update({"ssh_features", "x11_session"})
        if "clickhouse_required" in fixtures:
            result.add("clickhouse")
        if "mysql_required" in fixtures:
            result.add("mysql")
        if "vnc_required" in fixtures:
            result.add("vnc")
        if "ard_required" in fixtures:
            result.add("ard")
        if mode == "native":
            result.add("display")
            if "module_signed_archive" in fixtures:
                result.add("signed-module")
            if "module_legacy_roster" in fixtures:
                result.update({"signed-module", "signed-roster"})
            if "module_signed_mfa_archive" in fixtures:
                result.add("signed-mfa")
            if "module_signed_mail_archive" in fixtures:
                result.add("signed-mail")
            elif {"mail_server", "mail_storage", "file_open_mail"} & fixtures:
                result.add("legacy-mail-imap")
            if "module_signed_screenshot_archive" in fixtures:
                result.add("signed-screenshot")
            if "module_signed_vnc_server_archive" in fixtures:
                result.add("signed-local-vnc")
            if "module_signed_rdp_server_archive" in fixtures:
                result.add("signed-local-rdp")
            if "module_signed_servers_archive" in fixtures:
                result.add("signed-local-servers")
            if "taoffice_signed_media" in fixtures:
                result.add("signed-taoffice-video")
            if "taoffice_signed_pdf" in fixtures:
                result.add("signed-taoffice-pdf")
            if "taoffice_signed_excel" in fixtures:
                result.add("signed-taoffice-excel")
            if "taoffice_signed_word" in fixtures:
                result.add("signed-taoffice-word")
            if "taoffice_signed_project" in fixtures:
                result.add("signed-taoffice-project")
            if "taoffice_signed_ppt" in fixtures:
                result.add("signed-taoffice-ppt")
            if "taoffice_signed_visio" in fixtures:
                result.add("signed-taoffice-visio")
            if "taoffice_signed_image" in fixtures:
                result.add("signed-taoffice-image")
            if "calculator_signed" in fixtures:
                result.add("signed-calculator")
            if "module_signed_voice_archive" in fixtures:
                result.add("signed-local-voice")
            if "module_signed_sockscap_archive" in fixtures:
                result.add("signed-sockscap")
            if "module_signed_vnc_archive" in fixtures:
                result.add("signed-vnc")
            if "module_signed_rdp_archive" in fixtures:
                result.add("signed-rdp")
            if case.id in LIFECYCLE_CASES:
                slug = LIFECYCLE_CASES[case.id]
                lifecycle_cap = {
                    "mfa": "signed-mfa-lifecycle",
                    "servers": "signed-local-servers-lifecycle",
                    "sockscap": "signed-sockscap-lifecycle",
                    "screenshot": "signed-screenshot-lifecycle",
                    "ai-voice-local": "signed-local-voice-lifecycle",
                    "mail": "signed-mail-lifecycle",
                    "vnc-client": "signed-vnc-lifecycle",
                    "rdp-client": "signed-rdp-lifecycle",
                    "rdp-server": "signed-local-rdp-lifecycle",
                    "vnc-server": "signed-local-vnc-lifecycle",
                }[slug]
                result.add(lifecycle_cap)
            if fixtures & {"module_legacy_install", "module_legacy_mfa"}:
                result.add("first-upgrade-installer" if case.id == "TC-MODULES-040" else "legacy-installer")
            if fixtures & {"backup_cloud", "credential_store"}:
                result.add("secret-service")
            if "dual_display_required" in fixtures:
                result.add("dual-display")
            if "macos_updater" in fixtures:
                result.add("updater")
            if fixtures & {"jdtls_required", "java25_projects", "java_test_bundle", "java_sample_projects", "sortable_java_fixtures"}:
                result.add("java")
            if "java_real_project" in fixtures:
                result.update({"java", "java-real-project"})
            if "java25_projects" in fixtures:
                result.add("java25")
            if "java_test_bundle" in fixtures or "debug" in case.tags:
                result.update({"java", "java-bundles"})
            if any("native_ime_keys" in step for step in case.steps):
                result.add("ime")
            if "linux_x11_required" in fixtures:
                result.add("x11")
            # RDP server/client cases: the probe and Tk target ship with the
            # QA build; audio, the Windows TermService baseline and the Linux
            # xrdp reference server are provisioned by ci_services/ci_rdp.
            if "rdp_server_required" in fixtures:
                result.add("rdp")
            if "rdp_audio_required" in fixtures:
                result.update({"rdp", "audio"})
            if "rdp_baseline_required" in fixtures:
                result.update({"rdp", "rdp-baseline"})
            if "xrdp_server_required" in fixtures:
                result.update({"rdp", "xrdp"})
            if "system_rdp_running" in fixtures:
                result.add("rdp")
            if any("host_mstsc" in step for step in case.steps):
                result.add("mstsc")
            # Performance budgets are only meaningful on optimised code; the
            # whole entry then uses the release QA build.
            if "release_build_required" in fixtures:
                result.add("release")
    return sorted(result)


def platform_required(case, target: str, cache: dict) -> bool:
    """True when the case cannot run on at least one other native platform.

    Such cases stay in every nightly entry; only the fully shared remainder is
    sampled by the tier-B policy.
    """
    key = (case.id, target)
    if key not in cache:
        others = [platform for platform in ("Linux", "Windows", "macOS") if platform != target]
        cache[key] = any(native_support(case, other) is not None for other in others)
    return cache[key]


def opt_in_gap(case, opt_in: dict, environ=None) -> str | None:
    """Return the reason this case needs a credential the planner cannot supply.

    A fixture such as ``tao_real_provider`` is opt-in: without its key it skips
    itself at setup. A skipped case still counts as a failure for the strict CI
    report, and provisioning a native build that can only skip wastes a runner.
    The planner therefore turns the missing credential into a declared
    capability gap. ``policy.yaml`` owns the fixture -> variables mapping, with
    optional per-case overrides for a case that pins one specific provider.
    """
    environ = os.environ if environ is None else environ
    for fixture in case.fixtures:
        entry = opt_in.get(fixture)
        if not entry:
            continue
        entry = {**entry, **(entry.get("cases") or {}).get(case.id, {})}
        variables = [str(name) for name in entry.get("env") or []]
        if any(str(environ.get(name, "")).strip() for name in variables):
            continue
        return entry.get("reason") or f"{fixture} credential is absent on this host"
    return None


def make_plan(args, *, cases=None, features=None) -> dict:
    cases = discover(Path("qa-ui-auto-tests/cases")) if cases is None else cases
    by_id = {case.id: case for case in cases}
    if len(by_id) != len(cases):
        raise ValueError("duplicate case IDs")
    policy = yaml.safe_load(POLICY.read_text(encoding="utf-8"))
    opt_in = policy.get("opt_in") or {}
    dependencies = yaml.safe_load(DEPENDENCIES.read_text(encoding="utf-8")) or {}
    known = set(by_id)
    registered = set(policy["cases"])
    if known != registered:
        raise ValueError(f"CI policy catalog differs: new={sorted(known-registered)}, removed={sorted(registered-known)}")
    # Validate the entire DAG, including currently unselected cases.
    dependency_order(set(dependencies), dependencies, known)
    platforms = csv(args.platforms or "linux,windows,macos")
    modes = csv(args.modes or "browser,native")
    if not platforms or set(platforms) - PLATFORMS.keys():
        raise ValueError("platforms must contain linux, windows and/or macos")
    if not modes or set(modes) - {"browser", "native"}:
        raise ValueError("modes must contain browser and/or native")
    macos_runner = getattr(args, "macos_runner", "") or "macos-15"
    if macos_runner not in MACOS_RUNNERS:
        raise ValueError("macos_runner must contain: " + ", ".join(MACOS_RUNNERS))
    linux_profiles = csv(getattr(args, "linux_profiles", "") or DEFAULT_LINUX_PROFILE)
    if not linux_profiles or set(linux_profiles) - LINUX_PROFILES.keys():
        raise ValueError("linux_profiles must contain: " + ", ".join(LINUX_PROFILES))
    features = load_features() if features is None else list(features)
    feature_ids = {f.id for f in features}
    tags = {tag for case in cases for tag in case.tags}
    requested, wanted_features, wanted_tags = set(csv(args.case_ids)), set(csv(args.features)), set(csv(args.tags))
    for label, supplied, available in [("cases", requested, known), ("features", wanted_features, feature_ids),
                                        ("tags", wanted_tags, tags)]:
        if supplied - available:
            raise ValueError(f"unknown {label}: {sorted(supplied-available)}")
    pair_scope = ci_retry_pairs.parse(args, requested, platforms, modes, linux_profiles, dependencies, known,
                                      dependency_order)
    scope = args.scope
    nightly_enabled = bool(getattr(args, "nightly_policy", False))
    nightly = None
    night = None
    sample_percent = int(getattr(args, "native_sample_percent", 0) or DEFAULT_SAMPLE_PERCENT)
    if nightly_enabled:
        if scope != "all":
            raise ValueError("nightly policy requires scope=all")
        label = str(getattr(args, "night_label", "") or "").strip()
        try:
            night = dt.date.fromisoformat(label) if label else night_label()
        except ValueError as exc:
            raise ValueError(f"invalid night_label: {label}") from exc
        windows_nights = os.environ.get("QA_WINDOWS_NIGHTS") or DEFAULT_WINDOWS_NIGHTS
        platforms = platforms_for_night(platforms, night, enabled=True, nights=windows_nights)
        if not platforms:
            raise ValueError("nightly policy excluded every platform")
        nightly = {"night": night.isoformat(), "weekday": WEEKDAYS[night.weekday()],
                   "windows": windows_enabled(night, windows_nights),
                   "windows_nights": windows_nights, "platforms": platforms,
                   "sample_percent": sample_percent, "entries": {}}
    required_cache: dict = {}
    explicit = requested | {c.id for c in cases if wanted_features.intersection(c.covers)
                            or wanted_tags.intersection(c.tags)}
    if scope in {"all", "smoke"} and explicit:
        raise ValueError("all/smoke cannot be combined with selectors; use selected or impacted")
    if scope == "selected" and not explicit:
        raise ValueError("selected scope requires case_ids, features or tags")
    head = commit(args.head or "HEAD")
    if head != commit("HEAD"):
        raise ValueError("checkout the requested head before planning")
    installation_profile = getattr(args, "module_profile", "default") or "default"
    release_run = getattr(args, "first_release_run", "")
    installation = {}
    requires_plugin = {}
    if installation_profile != "default":
        if (installation_profile not in {"core-only", "full"} or scope != "selected"
                or "crash-regression" not in wanted_tags):
            raise ValueError("module_profile requires selected scope with the crash-regression tag")
        if installation_profile == "core-only" and release_run:
            raise ValueError("core-only profile cannot consume a signed release roster")
        if installation_profile == "full" and "native" in modes and (not release_run.isdigit() or int(release_run) < 1):
            raise ValueError("full native profile requires a matching Release Bundle run ID")
        roster = module_profile.roster()
        requires_plugin = policy.get("requires_plugin", {})
        module_slugs = {path.parent.name for path in Path("src-tauri/plugins").glob("*/module.json")}
        if set(requires_plugin) - known or set(requires_plugin.values()) - module_slugs:
            raise ValueError("invalid plugin dependency in the case catalog")
        installation = {"name": installation_profile, "source": head, "release_run": release_run,
                        "modules": roster if installation_profile == "full" else {}}
    changed, base, ancestor, impact = [], None, None, None
    reasons = {cid: ["explicit selector"] for cid in explicit}
    if scope == "impacted":
        if not args.base:
            raise ValueError("impacted requires an explicit base")
        base = commit(args.base)
        ancestor, changed = diff_paths(base, head)
        # Removed mappings still contribute ownership.
        previous = subprocess.check_output(["git", "show", f"{base}:qa-ui-auto-tests/feature-list.md"])
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "features.md"
            path.write_bytes(previous)
            features = features + load_features(path)
        impact = impact_plan(cases, features, changed, "Linux", explicit)
        selected = set(impact["selected_cases"])
        if any(p.startswith((".github/", "qa-ui-auto-tests/ci/")) for p in changed):
            selected.update(known)
            impact["selection_reason"] = "shared CI execution/configuration changes"
        for cid in selected:
            reasons.setdefault(cid, []).append(impact["selection_reason"])
    elif scope == "selected":
        selected = explicit
    else:
        selected = known if scope == "all" else set(policy["smoke"])
        for cid in selected:
            reasons[cid] = [scope]
    ordered = dependency_order(selected | explicit, dependencies, known)
    for cid in ordered:
        reasons.setdefault(cid, ["prerequisite"])
    entries, gaps, not_applicable, reachable, declared_applicable = [], [], [], set(), set()
    pr_excluded = set()
    for platform_key in platforms:
        target, default_runner, arch = PLATFORMS[platform_key]
        if platform_key == "macos":
            default_runner, arch = macos_runner, MACOS_RUNNERS[macos_runner]
        for mode in modes:
            # Only native desktops expand: browser retains its existing runner.
            profiles = linux_profiles if platform_key == "linux" and mode == "native" else [""]
            for profile_name in profiles:
                only = pair_scope.required.get(ci_retry_pairs.key(platform_key, mode, profile_name), set()) if pair_scope else None
                if only is not None and not only:
                    continue
                profile = LINUX_PROFILES.get(profile_name)
                runner = profile.runner if profile else default_runner
                combination = {"platform": platform_key, "mode": mode}
                if profile:
                    combination["linux_profile"] = profile_name
                eligible = []
                for cid in ordered:
                    if only is not None and cid not in only:
                        continue
                    case = by_id[cid]
                    if mode not in case.modes:
                        not_applicable.append({"case": cid, **combination,
                                               "reason": "case does not declare this mode"})
                        continue
                    declared_platforms = case.native_platforms if mode == "native" else case.browser_platforms
                    if not declared_platforms or target in declared_platforms:
                        declared_applicable.add(cid)
                    if installation_profile == "core-only" and cid in requires_plugin:
                        not_applicable.append({"case": cid, **combination, "requires_plugin": requires_plugin[cid],
                                               "reason": "requires a module installed only in the full profile"})
                        continue
                    reason = native_support(case, target) if mode == "native" else browser_support(case, target)
                    if reason:
                        not_applicable.append({"case": cid, **combination, "reason": reason})
                        continue
                    if case.skip:
                        reason = f"case declares skip: {case.skip}"
                    unavailable = policy.get("unavailable", {}).get(cid, {})
                    reason = reason or unavailable.get(f"{platform_key}/{mode}")
                    if profile:
                        reason = reason or profile_support(case, profile_name)
                    if reason:
                        gaps.append({"case": cid, **combination, "reason": reason})
                        continue
                    # Opt-in credentials are a declared gap, not a runtime skip
                    # the strict report would count as a failure.
                    opt_in_reason = opt_in_gap(case, opt_in)
                    if opt_in_reason:
                        gaps.append({"case": cid, **combination, "reason": opt_in_reason})
                        continue
                    eligible.append(case)
                if nightly_enabled and mode == "native" and eligible:
                    always = {case.id for case in eligible
                              if "crash-regression" in case.tags
                              or platform_required(case, target, required_cache)}
                    chosen_ids, nightly_reasons, nightly_entry = nightly_select(
                        eligible, dependencies, always_ids=always,
                        percent=sample_percent, night=night)
                    by_eligible = {case.id: case for case in eligible}
                    eligible = [by_eligible[case_id] for case_id in chosen_ids]
                    for case_id, why in nightly_reasons.items():
                        bucket = reasons.setdefault(case_id, [])
                        if why not in bucket:
                            bucket.append(why)
                    nightly["entries"][f"{platform_key}/{mode}/{profile_name or '-'}"] = {
                        **nightly_entry, "platform": target, "profile": profile_name}
                # A Wayland/Mutter dual-output desktop changes global window
                # placement and pointer coordinates for every native case. Run
                # the dual-display cases in their own entry so ordinary cases
                # retain the single-display desktop they were authored for.
                variants = [("", eligible)]
                if profile and mode == "native" and "dual-display" in capabilities(eligible, mode):
                    dual_ids = {c.id for c in eligible if "dual_display_required" in c.fixtures}
                    # Keep prerequisites with the variant that needs them.
                    expanded_dependencies = True
                    while expanded_dependencies:
                        expanded_dependencies = False
                        for cid in tuple(dual_ids):
                            for previous in dependencies.get(cid, []):
                                if previous in {c.id for c in eligible} and previous not in dual_ids:
                                    dual_ids.add(previous)
                                    expanded_dependencies = True
                    if dual_ids and dual_ids != {c.id for c in eligible}:
                        variants = [("", [c for c in eligible if c.id not in dual_ids]),
                                    ("dual-display", [c for c in eligible if c.id in dual_ids])]
                for variant, variant_cases in variants:
                    if getattr(args, "event_name", "") == "pull_request":
                        # Signed module packages are intentionally not built
                        # for pull requests (signing keys never sign PR code),
                        # so signed-capability cases are capability gaps here
                        # rather than scheduled entries with missing artifacts.
                        removed = {c.id for c in variant_cases
                                   if any(cap.startswith("signed-") for cap in capabilities([c], mode))}
                        if removed:
                            progressed = True
                            while progressed:
                                progressed = False
                                for candidate in variant_cases:
                                    if candidate.id not in removed and set(dependencies.get(candidate.id, [])) & removed:
                                        removed.add(candidate.id)
                                        progressed = True
                            for cid in sorted(removed):
                                gaps.append({"case": cid, **combination,
                                             "reason": "signed module artifacts are not built for pull requests"})
                                pr_excluded.add(cid)
                            variant_cases = [c for c in variant_cases if c.id not in removed]
                    ids = [c.id for c in variant_cases]
                    for cid in ids:
                        if set(dependencies.get(cid, [])) - set(ids):
                            raise ValueError(f"prerequisite unavailable for {platform_key}/{profile_name}/{mode}/{cid}")
                    if not ids:
                        continue
                    reachable.update(ids)
                    entry_id = f"{platform_key}-{mode}"
                    if profile_name and profile_name != DEFAULT_LINUX_PROFILE:
                        entry_id = f"linux-{profile_name}-{mode}"
                    if variant:
                        entry_id += f"-{variant}"
                    entry_capabilities = capabilities(variant_cases, mode)
                    if mode == "native" and getattr(args, "native_release", False):
                        entry_capabilities = sorted(set(entry_capabilities) | {"release"})
                    expected_desktop = (profile.identity(
                        profile_name, dual_display="dual-display" in entry_capabilities
                    ) if profile else {})
                    entries.append({"id": entry_id, "platform": target, "platform_key": platform_key,
                                    "runner": runner, "arch": arch, "mode": mode, "selected_ids": ids,
                                    "linux_profile": profile_name, "linux_wrapper": profile.wrapper if profile else "",
                                    "desktop": expected_desktop,
                                    "cache_key": profile_name if profile_name and profile_name != DEFAULT_LINUX_PROFILE else platform_key,
                                    "capabilities": entry_capabilities,
                                    "case_digests": {c.id: input_digest(c.source_path) for c in variant_cases}})
    # One Linux native entry owns Rust contracts, independent of desktop.
    rdp_unit_owner = next((entry["id"] for entry in entries
                           if entry["platform_key"] == "linux" and entry["mode"] == "native"
                           and "rdp" in entry["capabilities"]), None)
    for entry in entries:
        entry["rdp_unit_contracts"] = entry["id"] == rdp_unit_owner
    # Feature/tag selectors include members declared for other modes or
    # platforms. Literal case IDs and unavailable eligible cases remain strict.
    selector_inapplicable = explicit - requested - declared_applicable
    profile_inapplicable = requires_plugin.keys() if installation_profile == "core-only" else set()
    unreachable = explicit - reachable - selector_inapplicable - profile_inapplicable - pr_excluded
    if unreachable:
        raise ValueError(f"explicit cases unavailable in requested combinations: {sorted(unreachable)}")
    if not entries and scope != "impacted":
        raise ValueError("selection contains no runnable cases")
    from .ci_macos_host import compact_request
    from .ci_sharding import schedule
    entries, groups, builds = schedule(entries, by_id, dependencies, scope=scope,
        shards=getattr(args, "shards", "auto"), browser_workers=getattr(args, "browser_workers", 2),
        modular_release=bool(installation), compact_macos=compact_request(args))
    if installation_profile == "full":
        for entry in entries:
            if entry["mode"] == "native":
                entry["capabilities"].append("full-module-profile")
    return {"schema": "qa-ui-auto.ci-selection.v1", "groups": groups, "builds": builds, "head": head, "base": base,
            "linux_profiles": linux_profiles, "macos_runner": macos_runner,
            "native_release": bool(getattr(args, "native_release", False)),
            "modular_rdp_p95": bool(getattr(args, "modular_rdp_p95", False)),
            **({"module_profile": installation} if installation else {}),
            **({"paired_selection": pair_scope.receipt(entries)} if pair_scope else {}),
            "merge_base": ancestor, "scope": scope, "changed_paths": changed,
            "identity": execution_identity(Path.cwd()), "reasons": reasons, "impact": impact,
            "entries": entries, "gaps": gaps, "no_relevant_changes": not entries,
            "not_applicable": not_applicable, "nightly": nightly,
            "run_id": os.environ.get("GITHUB_RUN_ID"), "attempt": os.environ.get("GITHUB_RUN_ATTEMPT"),
            "unreviewed": [cid for cid in ordered if set(by_id[cid].tags) & {"needs-review", "legacy-imported"}]}


def selection_entry(path: Path, entry_id: str, *, verify: bool = True) -> tuple[dict, dict]:
    manifest = json.loads(path.read_text(encoding="utf-8"))
    if manifest.get("schema") != "qa-ui-auto.ci-selection.v1":
        raise ValueError("unsupported CI selection schema")
    matches = [e for e in manifest["entries"] if e["id"] == entry_id]
    if len(matches) != 1:
        raise ValueError(f"unknown/duplicate selection entry: {entry_id}")
    entry = matches[0]
    if verify:
        actual_identity = execution_identity(Path.cwd())
        actual_head = commit("HEAD")
        if actual_head != manifest["head"] or actual_identity != manifest["identity"]:
            details = []
            if actual_head != manifest["head"]:
                details.append(f"head {actual_head} != {manifest['head']}")
            for key in ("source_sha256", "runner_sha256"):
                if actual_identity.get(key) != manifest["identity"].get(key):
                    details.append(f"{key} differs ({actual_identity.get(key)} != {manifest['identity'].get(key)})")
            raise ValueError("CI selection source/runner identity does not match checkout: " + "; ".join(details))
        by_id = {c.id: c for c in discover(Path("qa-ui-auto-tests/cases"))}
        for cid in entry["selected_ids"]:
            if cid not in by_id or input_digest(by_id[cid].source_path) != entry["case_digests"][cid]:
                raise ValueError(f"CI case changed since planning: {cid}")
    return manifest, entry


def github_output(name: str, value: str) -> None:
    if path := os.environ.get("GITHUB_OUTPUT"):
        with open(path, "a", encoding="utf-8") as stream:
            stream.write(f"{name}={value}\n")


def aggregate(manifest: dict, root: Path) -> dict:
    from .runner_receipt import verify_runner_receipt
    from .ci_sharding import validate_partition
    if "groups" in manifest:
        validate_partition(manifest["groups"], manifest["entries"])
    entries, failures = [], []
    build_hashes = {}
    for entry in manifest["entries"]:
        entry_root = root / entry["id"]
        group_id = entry.get("group_id", entry["id"])
        seen, totals = set(), Counter()
        errors = []
        summaries = sorted(entry_root.rglob("run-*/summary.json"))
        for path in summaries:
            try:
                summary = json.loads(path.read_text(encoding="utf-8"))
                receipt = json.loads(path.with_name("runner_receipt.json").read_text(encoding="utf-8"))
                if not verify_runner_receipt(receipt).get("valid"):
                    raise ValueError("invalid runner receipt")
                digest = "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()
                if not any(a.get("path") == "summary.json" and a.get("sha256") == digest for a in receipt["artifacts"]):
                    raise ValueError("receipt does not bind summary")
                if receipt.get("purpose") != entry["mode"] + "-runner":
                    raise ValueError("receipt mode differs")
                if receipt.get("exitCode") != summary["exit_code"]:
                    raise ValueError("receipt exit code differs")
                if (summary.get("dry_run") is not False or not summary.get("identity_stable")
                        or summary.get("identity") != manifest["identity"]):
                    raise ValueError("stale, unstable or dry-run evidence")
                if summary["mode"] != entry["mode"] or summary["platform"] not in {entry["platform"], "Darwin" if entry["platform"] == "macOS" else entry["platform"]}:
                    raise ValueError("wrong platform/mode")
                if entry["mode"] == "native":
                    identity = summary.get("native_identity", {})
                    build = json.loads((entry_root / "build-identity.json").read_text(encoding="utf-8"))
                    if (identity.get("identifier") != "com.taomni.app.qa"
                            or identity.get("binary_sha256") != build.get("binary_sha256")
                            or identity.get("source_sha256") != manifest["identity"]["source_sha256"]):
                        raise ValueError("native binary identity differs from build/source")
                    if build_id := entry.get("build_id"):
                        digest = identity["binary_sha256"]
                        if build_hashes.setdefault(build_id, digest) != digest:
                            raise ValueError("shards used different binaries for the same build")
                    if entry.get("desktop"):
                        desktop = summary.get("desktop_identity", {})
                        if desktop.get("ready") is not True or any(
                                desktop.get(key) != value for key, value in entry["desktop"].items()):
                            raise ValueError("native desktop profile/session differs from selection")
                ids = [c["id"] for c in summary["cases"]]
                counts = Counter(c["status"] for c in summary["cases"])
                expected_totals = {"total": len(ids), **{k: counts[k] for k in ("passed", "failed", "skipped")}}
                if summary.get("totals") != expected_totals or set(counts) - {"passed", "failed", "skipped"}:
                    raise ValueError("summary totals/statuses disagree with case results")
                if len(ids) != len(set(ids)):
                    raise ValueError("duplicate case IDs inside summary")
                if seen.intersection(ids) or set(ids) != set(summary["selection"]["selected"]):
                    raise ValueError("duplicate/mismatched case results")
                if not set(ids).issubset(entry["selected_ids"]):
                    raise ValueError("unplanned case results")
                for case in summary["cases"]:
                    cid = case["id"]
                    if case.get("case_sha256") != entry["case_digests"][cid]:
                        raise ValueError(f"case identity mismatch: {cid}")
                    if manifest.get("module_profile"):
                        module_profile.verify_receipt(manifest["module_profile"], entry["mode"], case.get("module_profile"))
                    totals[case["status"]] += 1
                    if case["status"] != "passed":
                        message = (case.get("failure") or {}).get("message") or case.get("fixtures_skipped") or case["status"]
                        failures.append({"entry": entry["id"], "group_id": group_id, "case": cid, "message": message[:2500]})
                seen.update(ids)
            except (KeyError, ValueError, OSError) as exc:
                errors.append(f"{path.relative_to(root)}: {exc}")
        if seen != set(entry["selected_ids"]):
            errors.append(f"missing results: {sorted(set(entry['selected_ids'])-seen)}")
        outcome = entry_root / "ci-outcome.json"
        try:
            actual = json.loads(outcome.read_text(encoding="utf-8"))
            if actual.get("head") != manifest["head"] or actual.get("entry") != entry["id"]:
                errors.append("execution head/entry differs")
            if (actual.get("selection_sha256") != selection_digest(manifest)
                    or actual.get("run_id") != manifest.get("run_id")
                    or actual.get("attempt") != manifest.get("attempt")):
                errors.append("execution selection/run identity differs")
            if actual.get("exit_code") != 0:
                errors.append(actual.get("error", "execution failed"))
        except (OSError, ValueError):
            errors.append("missing execution outcome (build/setup/cancellation)")
        failures.extend({"entry": entry["id"], "group_id": group_id, "case": "infrastructure", "message": e[:2500]} for e in errors)
        entries.append({"id": entry["id"], "group_id": group_id, "selected": len(entry["selected_ids"]),
                        "linux_profile": entry.get("linux_profile", ""), "desktop": entry.get("desktop", {}),
                        "counts": dict(totals), "errors": errors})
    groups = {}
    for entry in entries:
        group = groups.setdefault(entry["group_id"], {"id": entry["group_id"], "selected": 0,
                                  "counts": Counter(), "errors": [], "shards": []})
        group["selected"] += entry["selected"]
        group["counts"].update(entry["counts"])
        group["errors"].extend(entry["errors"])
        group["shards"].append(entry["id"])
    infrastructure_errors = [
        {"entry": entry["id"], "message": error}
        for entry in entries
        for error in entry["errors"]
    ]
    return {"head": manifest["head"], "run_id": manifest.get("run_id"), "attempt": manifest.get("attempt"),
            "entries": entries, "groups": list(groups.values()), "build_hashes": build_hashes, "failures": failures,
            **({"paired_selection": manifest["paired_selection"]} if "paired_selection" in manifest else {}),
            "gaps": manifest["gaps"], "nightly": manifest.get("nightly"),
            "not_applicable": manifest.get("not_applicable", []),
            "unreviewed": manifest["unreviewed"],
            # `passed` remains a strict all-cases signal for consumers that
            # need it. `report_ok` is the workflow gate: case failures are
            # report content, while missing/invalid execution evidence is not.
            "passed": not failures,
            "report_ok": not infrastructure_errors,
            "infrastructure_errors": infrastructure_errors}


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    subs = parser.add_subparsers(dest="command", required=True)
    plan = subs.add_parser("plan")
    for name, default in [("scope", "smoke"), ("head", ""), ("base", ""),
                          ("platforms", ""), ("modes", ""),
                          ("linux_profiles", DEFAULT_LINUX_PROFILE), ("macos_runner", "macos-15"), ("shards", "auto"),
                          ("case_ids", ""), ("features", ""), ("tags", ""),
                          ("module_profile", "default"), ("first_release_run", ""), ("event_name", "")]:
        plan.add_argument("--" + name.replace("_", "-"), default=os.environ.get("QA_" + name.upper()) or default)
    plan.add_argument("--browser-workers", type=int, default=int(os.environ.get("QA_BROWSER_WORKERS") or 2))
    plan.add_argument("--exact-cases", action="store_true", default=os.environ.get("QA_EXACT_CASES", "").lower() in {"true", "1"})
    plan.add_argument("--native-release", action="store_true",
                      default=os.environ.get("QA_NATIVE_RELEASE", "").lower() in {"true", "1"})
    plan.add_argument("--modular-rdp-p95", action="store_true",
                      default=os.environ.get("QA_MODULAR_RDP_P95", "").lower() in {"true", "1"})
    plan.add_argument("--nightly-policy", action="store_true",
                      default=os.environ.get("QA_NIGHTLY_POLICY", "").lower() in {"true", "1"})
    plan.add_argument("--night-label", default=os.environ.get("QA_NIGHT_LABEL") or "")
    plan.add_argument("--native-sample-percent", type=int,
                      default=int(os.environ.get("QA_NIGHTLY_SAMPLE_PERCENT") or 0))
    plan.add_argument("--output", type=Path, default=Path("qa-ui-auto-report/selection.json"))
    report = subs.add_parser("report")
    report.add_argument("--selection", type=Path, required=True)
    report.add_argument("--reports", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        if args.command == "plan":
            if args.scope not in {"smoke", "all", "impacted", "selected"}:
                raise ValueError("unknown scope")
            result = make_plan(args)
            write_json(args.output, result)
            matrix = {"include": [{k: e[k] for k in ("id", "runner", "arch", "mode", "platform_key", "capabilities",
                                                     "linux_profile", "linux_wrapper", "cache_key", "rdp_unit_contracts", "build_id", "workers")} for e in result["entries"]]}
            if args.first_release_run and args.module_profile != "full" and not any("first-upgrade-installer" in job["capabilities"] for job in matrix["include"]):
                raise ValueError("first_release_run requires the native first-upgrade case TC-MODULES-040")
            github_output("matrix", json.dumps(matrix, separators=(",", ":")))
            for mode in ("native",):
                items = [e for e in matrix["include"] if e["mode"] == mode]
                github_output(mode + "_matrix", json.dumps({"include": items}, separators=(",", ":")))
                github_output("has_" + mode, str(bool(items)).lower())
            # macOS browser shards are scheduled separately so native shards get
            # the scarce macOS slots first; Linux/Windows keep the shared matrix.
            macos_browser = [e for e in matrix["include"]
                             if e["mode"] == "browser" and e["platform_key"] == "macos"]
            other_browser = [e for e in matrix["include"]
                             if e["mode"] == "browser" and e["platform_key"] != "macos"]
            github_output("browser_matrix", json.dumps({"include": other_browser}, separators=(",", ":")))
            github_output("macos_browser_matrix", json.dumps({"include": macos_browser}, separators=(",", ":")))
            github_output("has_browser", str(bool(other_browser)).lower())
            github_output("has_macos_browser", str(bool(macos_browser)).lower())
            github_output("build_matrix", json.dumps({"include": [{k: v for k, v in b.items() if k not in {"selected_ids", "case_digests"}} for b in result["builds"]]}, separators=(",", ":")))
            for platform_key in ('linux', 'windows', 'macos'):
                native = [e for e in matrix['include'] if e['mode'] == 'native' and e['platform_key'] == platform_key]
                estimates = {e['id']: e['estimated_seconds'] for e in result['entries']}
                native.sort(key=lambda e: (-estimates[e['id']], e['id']))
                builds = [{k: v for k, v in b.items() if k not in {'selected_ids', 'case_digests'}}
                          for b in result['builds'] if b['platform_key'] == platform_key]
                github_output(f'{platform_key}_native_matrix', json.dumps({'include': native}, separators=(',', ':')))
                github_output(f'{platform_key}_build_matrix', json.dumps({'include': builds}, separators=(',', ':')))
                github_output(f'has_{platform_key}_native', str(bool(native)).lower())
            windows_contract = next((b["id"] for b in result["builds"] if b['platform_key'] == 'windows'), None)
            contracts = [{k: v for k, v in b.items() if k not in {'selected_ids', 'case_digests'}}
                         for b in result['builds'] if (b['platform_key'] == 'linux'
                         and (b['rdp_unit_contracts'] or 'dual-display' in b['capabilities'] or 'mobile' in b['capabilities']))
                         or b['id'] == windows_contract]
            github_output('contracts_matrix', json.dumps({'include': contracts}, separators=(',', ':')))
            github_output('has_contracts', str(bool(contracts)).lower())
            github_output("has_cases", str(bool(result["entries"])).lower())
            github_output("head", result["head"])
            if summary_path := os.environ.get("GITHUB_STEP_SUMMARY"):
                lines = ["# QA selection", "", f"Scope: `{result['scope']}`; commit: `{result['head']}`.", ""]
                lines += ci_retry_pairs.describe(result.get("paired_selection"))
                if result["base"]:
                    lines += [f"Base: `{result['base']}`; merge base: `{result['merge_base']}`.", "",
                              "Changed paths: " + ", ".join(f"`{p}`" for p in result["changed_paths"]), ""]
                for entry in result["entries"]:
                    lines += [f"<details><summary>{entry['id']}: {len(entry['selected_ids'])} cases</summary>", ""]
                    lines += [f"- `{cid}`: {', '.join(result['reasons'][cid])}" for cid in entry["selected_ids"]]
                    lines += ["", "</details>", ""]
                if not result["entries"]:
                    lines.append("No relevant executable cases; no platform execution claimed.")
                lines += ["", f"Not applicable: {len(result['not_applicable'])}; capability gaps: {len(result['gaps'])}."]
                nightly = result.get('nightly')
                if nightly:
                    lines.append(f"Nightly: night `{nightly['night']}` ({nightly['weekday']}), "
                                 f"Windows {'enabled' if nightly['windows'] else 'skipped'}, "
                                 f"native sample {nightly['sample_percent']}%.")
                with open(summary_path, "a", encoding="utf-8") as stream:
                    stream.write("\n".join(lines) + "\n")
            print(json.dumps(matrix, indent=2))
            return 0
        manifest = json.loads(args.selection.read_text(encoding="utf-8"))
        result = aggregate(manifest, args.reports)
        write_json(args.reports / "ci-summary.json", result)
        lines = ["# QA platform results", "", f"Commit: `{result['head']}`", ""]
        lines += ci_retry_pairs.describe(result.get("paired_selection"))
        lines.extend([
                 "| Combination | Selected | Passed | Failed | Skipped | Infrastructure errors |",
                 "|---|---:|---:|---:|---:|---:|"])
        for entry in result["groups"]:
            c = entry["counts"]
            lines.append(f"| {entry['id']} | {entry['selected']} | {c.get('passed',0)} | {c.get('failed',0)} | {c.get('skipped',0)} | {len(entry['errors'])} |")
        lines.extend(["", f"Declared capability gaps: {len(result['gaps'])}; unreviewed cases: {len(result['unreviewed'])}.",
                      "", "See selection.json and ci-summary.json for exact IDs, exclusions and failures."])
        nightly = result.get("nightly")
        if nightly:
            lines.append(f"Nightly coverage: night `{nightly['night']}` ({nightly['weekday']}), "
                         f"Windows {'enabled' if nightly['windows'] else 'skipped'}, "
                         f"native sample {nightly['sample_percent']}% per rotation window.")
        for failure in result["failures"]:
            message = failure["message"].replace("\n", " ").replace("`", "'")[:500]
            lines.append(f"\n- `{failure['entry']}/{failure['case']}`: {message}")
        if not result["entries"]:
            lines.append("No relevant executable cases; no platform execution claimed.")
        text = "\n".join(lines) + "\n"
        (args.reports / "summary.md").write_text(text, encoding="utf-8")
        if path := os.environ.get("GITHUB_STEP_SUMMARY"):
            with open(path, "a", encoding="utf-8") as stream:
                stream.write(text)
        print(text)
        return 0 if result["report_ok"] else 1
    except (ValueError, OSError, subprocess.CalledProcessError) as exc:
        print(f"qa-ci: {exc}", file=sys.stderr)
        return 2

if __name__ == "__main__":
    raise SystemExit(main())
