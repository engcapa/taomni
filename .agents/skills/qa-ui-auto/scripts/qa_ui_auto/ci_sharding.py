"""Deterministic, dependency-preserving scheduling for every hosted QA entry."""
from __future__ import annotations

from collections import Counter
from copy import deepcopy
import json
import math
from pathlib import Path
import statistics

ARM64_CAPABILITIES = {"display", "release", "secret-service", "ssh", "mysql", "rdp",
                      "audio", "java", "java-bundles", "legacy-mail-imap"}
ARM64_SERIAL_SECONDS = 30 * 60
ARM64_PEER_SECONDS = 20 * 60
MATRIX_FIELDS = ("id", "build_id", "runner", "arch", "mode", "platform_key",
                 "capabilities", "linux_profile", "linux_wrapper", "cache_key",
                 "rdp_unit_contracts", "workers")

COSTS = Path('qa-ui-auto-tests/ci/durations.json')
SHARED = {'ssh', 'ssh_posix', 'vnc', 'ard'}
# Browser shards aim for this wall-time budget per runner when the planner
# chooses an automatic shard count.  Native shards keep their existing
# per-case budget below.
AUTO_BROWSER_WALL_SECONDS = 900
AUTO_BROWSER_PARALLEL_CAPS = {
    ('linux', 'selected'): 3,
    ('windows', 'selected'): 3,
    ('macos', 'selected'): 2,
    ('linux', 'all'): 4,
    ('windows', 'all'): 5,
    ('macos', 'all'): 3,
}
AUTO_NATIVE_CAPS = {
    ('linux', 'selected'): 4,
    ('windows', 'selected'): 4,
    ('macos', 'selected'): 2,
    ('linux', 'all'): 4,
    ('windows', 'all'): 4,
    ('macos', 'all'): 4,
}


def fits_arm64(entry, seconds):
    return (entry["platform_key"] == "macos" and entry["mode"] == "native"
            and entry["runner"] in {"macos-15", "macos-26"} and entry["arch"] == "ARM64"
            and 0 < seconds <= ARM64_SERIAL_SECONDS
            and {"display", "release"} <= set(entry["capabilities"]) <= ARM64_CAPABILITIES)


def use_arm64_peer(entries, seconds):
    """A Linux build provides an admission point for the second ARM64 runner."""
    return (ARM64_PEER_SECONDS < seconds <= ARM64_SERIAL_SECONDS
            and any(e["platform_key"] == "linux" and e["mode"] == "native" for e in entries))


def retained_arm64_runtime(entry, recipes):
    """A branch hit affects admission only. The producer still verifies or rebuilds the archive."""
    if not recipes:
        return False
    from native_build import module_build_options
    options = module_build_options(entry["capabilities"])
    if options["signed_mail"] or options["modular_release"]:
        return False
    return ("rdp" if options["rdp_probe"] else "plain") in recipes


def execution_workers(entry):
    """Keep shared fixture users serial in both the supervisor and verifier."""
    serial = set(entry["capabilities"]) & (SHARED | {"ssh_features", "clickhouse"})
    return 1 if serial else entry.get("workers", 2)


def components(ids, dependencies):
    parent = {cid: cid for cid in ids}

    def root(cid):
        while parent[cid] != cid:
            parent[cid] = parent[parent[cid]]
            cid = parent[cid]
        return cid

    for cid in ids:
        for previous in dependencies.get(cid, []):
            if previous not in parent:
                raise ValueError(f'prerequisite unavailable for {cid}: {previous}')
            parent[root(cid)] = root(previous)
    groups = {}
    for cid in ids:
        groups.setdefault(root(cid), []).append(cid)
    return list(groups.values())


def split_signed_mail(entry, by_id, dependencies, capabilities):
    caps = set(entry['capabilities'])
    if entry['mode'] != 'native' or not {'signed-mail', 'legacy-mail-imap'} <= caps:
        return [entry]
    signed_ids = set()
    for unit in components(entry['selected_ids'], dependencies):
        unit_caps = capabilities([by_id[cid] for cid in unit], 'native')
        if 'signed-mail' in unit_caps and 'legacy-mail-imap' not in unit_caps:
            signed_ids.update(unit)
    if not signed_ids:
        return [entry]
    variants = []
    for signed in (False, True):
        ids = [cid for cid in entry['selected_ids'] if (cid in signed_ids) == signed]
        variant_caps = set(capabilities([by_id[cid] for cid in ids], 'native'))
        # The profile applies across every native build for this target.
        variant_caps.update(caps & {'release'})
        variants.append({
            **entry,
            'id': f"{entry['id']}-signed-mail" if signed else entry['id'],
            'selected_ids': ids,
            'capabilities': sorted(variant_caps),
            'case_digests': {cid: entry['case_digests'][cid] for cid in ids},
            'rdp_unit_contracts': entry['rdp_unit_contracts'] and not signed,
        })
    return variants


def schedule(entries, by_id, dependencies, *, scope, shards='auto', browser_workers=2, costs=None,
             modular_release=False, compact_macos=False, macos_reuse=()):
    from .ci import capabilities
    if shards != 'auto' and (not str(shards).isdigit() or not 1 <= int(shards) <= 8):
        raise ValueError('shards must be auto or an integer from 1 to 8')
    if not 1 <= browser_workers <= 4:
        raise ValueError('browser workers must be from 1 to 4')
    if costs is None:
        costs = json.loads(COSTS.read_text(encoding='utf-8'))['entries'] if COSTS.exists() else {}
    scheduled, groups = [], []
    selected_entries = entries
    if scope == 'selected' and not modular_release:
        selected_entries = [variant for entry in entries
                            for variant in split_signed_mail(entry, by_id, dependencies, capabilities)]
    for entry in selected_entries:
        ids = entry['selected_ids']
        groups.append({'id': entry['id'], 'selected_ids': ids})
        weights = costs.get(entry['id'], {})
        base_cost = 30.0 if entry['mode'] == 'native' else 15.0
        known = [max(1.0, float(weights[cid])) for cid in ids if cid in weights]
        # Unmeasured cases fall back to the measured median, but never below
        # the established per-mode baseline so a tiny known sample cannot
        # under-estimate new cases.
        default_cost = max(base_cost, statistics.median(known)) if known else base_cost
        default_cost = max(1.0, default_cost)
        def cost(cid):
            return max(1.0, float(weights.get(cid, default_cost)))
        units = components(ids, dependencies)
        buckets = {}
        # The disposable SSH feature realm issues one-hour tickets at setup.
        # Long sweeps can outlive them. Move the entire dependency component
        # ahead of ordinary work, keeping its original topological order.
        expiring = set()
        for unit in units:
            caps = capabilities([by_id[cid] for cid in unit], entry['mode'])
            if entry['mode'] == 'native' and 'ssh_features' in caps:
                expiring.update(unit)
            serial = entry['mode'] == 'native' or bool(SHARED.intersection(caps)) or len(unit) > 1
            bucket = 'serial' if serial else 'parallel'
            if (entry['mode'] == 'native' and scope != 'selected' and not modular_release
                    and shards != '1' and any(cap.startswith('signed-') for cap in caps)):
                bucket = 'signed'
            buckets.setdefault(bucket, []).append(unit)
        # Explicit 1 retains a single VM, and shared fixtures serialize that VM.
        if shards == '1':
            buckets = {'serial' if 'serial' in buckets else 'parallel': units}
        counts = {k: 1 for k in buckets}
        total = sum(cost(cid) for cid in ids)
        platform = entry.get('platform_key', '')
        bucket_scope = 'selected' if scope == 'selected' else 'all'
        if shards == 'auto':
            if entry['mode'] == 'native':
                cap = AUTO_NATIVE_CAPS.get((platform, bucket_scope), 4)
                if (compact_macos and scope == 'selected' and not modular_release
                        and fits_arm64(entry, total)
                        and sum(e['platform_key'] == 'macos' and e['mode'] == 'native'
                                for e in selected_entries) == 1
                        and (not use_arm64_peer(selected_entries, total)
                             or retained_arm64_runtime(entry, macos_reuse))):
                    cap = 1
                desired = min(cap, len(units),
                              max(1, math.ceil(total / (180 if scope == 'selected' else 900))))
                if buckets and len(buckets) == 1:
                    counts[next(iter(buckets))] = desired
                elif buckets:
                    # A dependency component is indivisible. Balance both
                    # classes without mixing signed inputs into early shards.
                    # A single signed shard would couple every package failure
                    # and leave the second matrix idle after one wave. Reserve
                    # two bins per substantial class on four-way full sweeps.
                    if desired >= 4 and all(len(units) >= 2 for units in buckets.values()):
                        loads = {k: sum(cost(cid) for u in batch for cid in u)
                                 for k, batch in buckets.items()}
                        if min(loads.values()) >= total * 0.2:
                            counts = dict.fromkeys(buckets, 2)
                    while sum(counts.values()) < desired:
                        choices = [k for k in buckets if counts[k] < len(buckets[k])]
                        key = max(choices, key=lambda k: sum(cost(cid) for u in buckets[k]
                                                            for cid in u) / (counts[k] + 1))
                        counts[key] += 1
            else:
                parallel_cost = sum(cost(cid) for unit in buckets.get('parallel', []) for cid in unit)
                if 'serial' in buckets:
                    # Auto shares one fixture setup. Explicit shard counts can split independent units.
                    counts['serial'] = 1
                if 'parallel' in buckets:
                    needed = max(1, math.ceil(parallel_cost / (AUTO_BROWSER_WALL_SECONDS * browser_workers)))
                    cap = AUTO_BROWSER_PARALLEL_CAPS.get((platform, bucket_scope), 3)
                    counts['parallel'] = min(needed, cap, len(buckets['parallel']))
        else:
            limit = int(shards)
            limit = max(limit, len(buckets))
            desired = min(limit, len(units))
            while sum(counts.values()) < desired:
                choices = [k for k in buckets if counts[k] < len(buckets[k])]
                if not choices:
                    break
                key = max(choices, key=lambda k: sum(cost(cid) for u in buckets[k] for cid in u) / counts[k] / (browser_workers if k == 'parallel' else 1))
                counts[key] += 1
        partitions = []
        for key, batch in sorted(buckets.items()):
            bins = [[] for _ in range(counts[key])]
            loads = [0.0] * len(bins)
            for unit in sorted(batch, key=lambda u: (-sum(cost(cid) for cid in u), u[0])):
                index = min(range(len(bins)), key=lambda i: (loads[i], i))
                bins[index].extend(unit)
                loads[index] += sum(cost(cid) for cid in unit)
            for assigned, load in zip(bins, loads):
                assigned_set = set(assigned)
                ordered = [cid for cid in ids if cid in assigned_set]
                ordered.sort(key=lambda cid: cid not in expiring)
                partitions.append((ordered, key, load))
        for index, (assigned, key, load) in enumerate(partitions):
            shard = deepcopy(entry)
            shard.update(group_id=entry['id'], shard_index=index, shard_count=len(partitions),
                         id=entry['id'] if len(partitions) == 1 else f"{entry['id']}-shard-{index + 1}",
                         selected_ids=assigned, estimated_seconds=round(load, 2),
                         workers=min(browser_workers, len(assigned)) if key == 'parallel' else 1)
            shard['capabilities'] = capabilities([by_id[cid] for cid in assigned], entry['mode'])
            # Preserve the parent's optimized build requirement even when only
            # one shard owns a performance case. One profile, one binary.
            if 'release' in entry['capabilities']:
                shard['capabilities'] = sorted(set(shard['capabilities']) | {'release'})
            shard['signed_mail_build'] = scope == 'selected' and (
                'signed-mail' in entry['capabilities'] and 'legacy-mail-imap' not in entry['capabilities']
            )
            if modular_release and entry['mode'] == 'native':
                shard['capabilities'] = sorted(
                    {'modular-release'} | {cap for cap in shard['capabilities'] if not cap.startswith('legacy-')}
                )
                shard['signed_mail_build'] = False
            shard['case_digests'] = {cid: entry['case_digests'][cid] for cid in assigned}
            shard['rdp_unit_contracts'] = entry['rdp_unit_contracts'] and index == 0
            scheduled.append(shard)
    validate_partition(groups, scheduled)
    # Build identity follows the target OS/architecture, not the desktop used
    # to execute a case. Linux follows release.yml's Ubuntu 22.04 baseline.
    optimized = {(e['platform_key'], e['arch']) for e in scheduled if e["mode"] == "native" and "release" in e["capabilities"]}
    for e in scheduled:
        if e["mode"] == "native" and (e['platform_key'], e['arch']) in optimized:
            e["capabilities"] = sorted(set(e["capabilities"]) | {"release"})
    builds = {}
    for entry in scheduled:
        entry['build_id'] = ''
        if entry['mode'] != 'native':
            continue
        profile = 'release' if 'release' in entry['capabilities'] else 'debug'
        key = f"native-build-{entry['platform_key']}-{entry['arch'].lower()}-{profile}"
        if modular_release:
            key += '-modular'
        elif entry['signed_mail_build']:
            key += '-signed-mail'
        entry['build_id'] = key
        if key not in builds:
            builds[key] = {**deepcopy(entry), 'id': key, 'profile': profile, 'capabilities': [], 'rdp_unit_contracts': False}
            if entry['platform_key'] == 'linux':
                builds[key].update(runner='ubuntu-22.04', linux_profile='ubuntu-22.04-x11',
                                   linux_wrapper='', desktop={}, cache_key='ubuntu-22.04-x11')
        build = builds[key]
        build['capabilities'] = sorted(set(build['capabilities']) | set(entry['capabilities']))
        build['rdp_unit_contracts'] |= entry['rdp_unit_contracts']
    return scheduled, groups, list(builds.values())


def validate_partition(groups, entries):
    if len({e['id'] for e in entries}) != len(entries):
        raise ValueError('duplicate shard entry IDs')
    if len({g['id'] for g in groups}) != len(groups):
        raise ValueError('duplicate shard group IDs')
    if {e.get('group_id', e['id']) for e in entries} != {g['id'] for g in groups}:
        raise ValueError('shard groups differ')
    for group in groups:
        shards = [e for e in entries if e.get('group_id', e['id']) == group['id']]
        actual = Counter(cid for e in shards for cid in e['selected_ids'])
        if actual != Counter(group['selected_ids']) or any(v != 1 for v in actual.values()):
            raise ValueError(f"missing or duplicate shard cases: {group['id']}")
